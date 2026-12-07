//! Generic [`nativeview_storage::StorageBackend`]-backed workspace persistence (`KvWorkspaceStore`)
//! shared by the `wasm32` browser `localStorage` path and host integration tests, plus structured
//! KV metadata helpers shared with the native WAL path.

use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;
use nativeview_engine::{PersistenceError, StateByteLen};
use nativeview_storage::{
    StorageBackend, StorageEntry, StorageError, StorageWriteOp, validate_namespace,
};

use crate::state::WorkspaceState;

use super::{
    KV_KEY_ACTIVE_VIEW, KV_KEY_CHECKSUM, KV_KEY_GENERATION, KV_KEY_SCHEMA_VERSION,
    KV_KEY_STATE_BLOB, PersistError, PersistOutcome, PersistRecoveryStats, STATE_FILE_NAME,
    STUDIO_BROWSER_STORAGE_NAMESPACE, STUDIO_SNAPSHOT_SCHEMA_VERSION, USER_FRAME0_FILE_NAME,
};

/// Sanitizes an arbitrary path into a collision-resistant `nativeview-storage` namespace
/// identifier suffixed with the 64-bit XXH64 digest of the full path.
#[must_use]
pub fn namespace_from_path(dir: &Path) -> String {
    let full = dir.to_string_lossy();
    let hash = xxh64(full.as_bytes(), 0);
    let stem = dir
        .file_name()
        .and_then(|s| s.to_str())
        .or_else(|| dir.to_str())
        .unwrap_or(STUDIO_BROWSER_STORAGE_NAMESPACE);
    let mut cleaned = String::with_capacity(stem.len().min(47) + 17);
    for ch in stem.chars() {
        if cleaned.len() >= 47 {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            cleaned.push(ch);
        } else {
            cleaned.push('_');
        }
    }
    if cleaned.is_empty() {
        cleaned.push_str("studio");
    }
    let candidate = format!("{cleaned}_{hash:016x}");
    if validate_namespace(&candidate).is_ok() {
        candidate
    } else {
        format!("studio_{hash:016x}")
    }
}

pub(super) fn metadata_write_ops(
    state: &WorkspaceState,
    generation: u64,
    payload_checksum: u64,
) -> [StorageWriteOp; 4] {
    [
        StorageWriteOp::Put {
            key: KV_KEY_GENERATION.to_vec(),
            value: generation.to_le_bytes().to_vec(),
        },
        StorageWriteOp::Put {
            key: KV_KEY_SCHEMA_VERSION.to_vec(),
            value: STUDIO_SNAPSHOT_SCHEMA_VERSION.to_le_bytes().to_vec(),
        },
        StorageWriteOp::Put {
            key: KV_KEY_ACTIVE_VIEW.to_vec(),
            value: state.current.active_view.title().as_bytes().to_vec(),
        },
        StorageWriteOp::Put {
            key: KV_KEY_CHECKSUM.to_vec(),
            value: payload_checksum.to_le_bytes().to_vec(),
        },
    ]
}

pub(super) fn reset_write_ops() -> [StorageWriteOp; 5] {
    [
        StorageWriteOp::Delete {
            key: KV_KEY_STATE_BLOB.to_vec(),
        },
        StorageWriteOp::Delete {
            key: KV_KEY_GENERATION.to_vec(),
        },
        StorageWriteOp::Delete {
            key: KV_KEY_SCHEMA_VERSION.to_vec(),
        },
        StorageWriteOp::Delete {
            key: KV_KEY_ACTIVE_VIEW.to_vec(),
        },
        StorageWriteOp::Delete {
            key: KV_KEY_CHECKSUM.to_vec(),
        },
    ]
}

fn read_u64_le<B: StorageBackend>(
    backend: &B,
    namespace: &str,
    key: &[u8],
) -> Result<Option<u64>, StorageError> {
    let Some(bytes) = backend.get(namespace, key)? else {
        return Ok(None);
    };
    let Ok(arr) = <[u8; 8]>::try_from(bytes.as_slice()) else {
        return Err(StorageError::Corrupt(
            "expected 8-byte u64 LE metadata entry".into(),
        ));
    };
    Ok(Some(u64::from_le_bytes(arr)))
}

fn read_u32_le<B: StorageBackend>(
    backend: &B,
    namespace: &str,
    key: &[u8],
) -> Result<Option<u32>, StorageError> {
    let Some(bytes) = backend.get(namespace, key)? else {
        return Ok(None);
    };
    let Ok(arr) = <[u8; 4]>::try_from(bytes.as_slice()) else {
        return Err(StorageError::Corrupt(
            "expected 4-byte u32 LE metadata entry".into(),
        ));
    };
    Ok(Some(u32::from_le_bytes(arr)))
}

/// Generic [`StorageBackend`]-backed workspace store used by `wasm32` (`BrowserStorage` over
/// `window.localStorage`) and host tests exercising the exact browser persistence path.
pub struct KvWorkspaceStore<B: StorageBackend> {
    backend: B,
    namespace: String,
    dir: PathBuf,
    state_file_path: PathBuf,
    frame0_path: PathBuf,
    initial_state: WorkspaceState,
    recovery: PersistRecoveryStats,
    generation: u64,
}

impl<B: StorageBackend> KvWorkspaceStore<B> {
    /// Opens or hydrates a KV-backed workspace store inside `namespace`.
    pub fn open_with_backend(
        backend: B,
        namespace: impl Into<String>,
        dir: impl Into<PathBuf>,
    ) -> Result<Self, PersistError> {
        let namespace = namespace.into();
        let dir = dir.into();
        let _ = backend.open(&namespace)?;

        let mut recovery = PersistRecoveryStats::default();
        let mut generation = 0u64;
        let mut corrupt_metadata = false;

        let stored_schema = match read_u32_le(&backend, &namespace, KV_KEY_SCHEMA_VERSION) {
            Ok(v) => v,
            Err(StorageError::Corrupt(_)) => {
                corrupt_metadata = true;
                None
            }
            Err(err) => return Err(PersistError::Storage(err)),
        };
        if !corrupt_metadata {
            match read_u64_le(&backend, &namespace, KV_KEY_GENERATION) {
                Ok(v) => generation = v.unwrap_or(0),
                Err(StorageError::Corrupt(_)) => corrupt_metadata = true,
                Err(err) => return Err(PersistError::Storage(err)),
            }
        }

        let initial_state = if corrupt_metadata {
            Self::recover_corrupt(&backend, &namespace, None, &mut recovery, &mut generation)?
        } else {
            let mut rotated_corrupt = false;
            if let Some(actual) = stored_schema {
                if actual > STUDIO_SNAPSHOT_SCHEMA_VERSION {
                    return Err(PersistError::Persistence(PersistenceError::SchemaMismatch {
                        expected: STUDIO_SNAPSHOT_SCHEMA_VERSION,
                        actual,
                    }));
                }
                if actual < STUDIO_SNAPSHOT_SCHEMA_VERSION {
                    match backend.get(&namespace, KV_KEY_STATE_BLOB) {
                        Ok(old_blob) => {
                            let mut ops = Vec::with_capacity(4);
                            if let Some(blob) = old_blob {
                                ops.push(StorageWriteOp::Put {
                                    key: format!("workspace/state.v{actual}").into_bytes(),
                                    value: blob,
                                });
                            }
                            ops.push(StorageWriteOp::Delete {
                                key: KV_KEY_STATE_BLOB.to_vec(),
                            });
                            ops.push(StorageWriteOp::Put {
                                key: KV_KEY_SCHEMA_VERSION.to_vec(),
                                value: STUDIO_SNAPSHOT_SCHEMA_VERSION.to_le_bytes().to_vec(),
                            });
                            ops.push(StorageWriteOp::Put {
                                key: KV_KEY_GENERATION.to_vec(),
                                value: 0u64.to_le_bytes().to_vec(),
                            });
                            backend.commit_batch(&namespace, &ops)?;
                            recovery.rotated_from_older_schema = Some(actual);
                            generation = 0;
                        }
                        Err(StorageError::Corrupt(_)) => {
                            rotated_corrupt = true;
                        }
                        Err(err) => return Err(PersistError::Storage(err)),
                    }
                }
            }

            if rotated_corrupt {
                Self::recover_corrupt(&backend, &namespace, None, &mut recovery, &mut generation)?
            } else {
                match backend.get(&namespace, KV_KEY_STATE_BLOB) {
                    Ok(Some(bytes)) => match WorkspaceState::from_bytes(&bytes) {
                        Some(decoded) => {
                            recovery.loaded_from_disk = true;
                            recovery.generation = generation;
                            decoded
                        }
                        None => Self::recover_corrupt(
                            &backend,
                            &namespace,
                            Some(bytes),
                            &mut recovery,
                            &mut generation,
                        )?,
                    },
                    Ok(None) => WorkspaceState::default(),
                    Err(StorageError::Corrupt(_)) => {
                        Self::recover_corrupt(&backend, &namespace, None, &mut recovery, &mut generation)?
                    }
                    Err(err) => return Err(PersistError::Storage(err)),
                }
            }
        };

        Ok(Self {
            backend,
            namespace,
            state_file_path: dir.join(STATE_FILE_NAME),
            frame0_path: dir.join(USER_FRAME0_FILE_NAME),
            dir,
            initial_state,
            recovery,
            generation,
        })
    }

    fn recover_corrupt(
        backend: &B,
        namespace: &str,
        quarantine_bytes: Option<Vec<u8>>,
        recovery: &mut PersistRecoveryStats,
        generation: &mut u64,
    ) -> Result<WorkspaceState, PersistError> {
        recovery.recovered_from_corrupt = true;
        *generation = generation.saturating_add(1);
        recovery.generation = *generation;
        let default_state = WorkspaceState::default();
        let default_bytes = default_state.to_bytes();
        let checksum = xxh64(&default_bytes, 0);
        let mut ops = Vec::with_capacity(6);
        if let Some(bad) = quarantine_bytes {
            ops.push(StorageWriteOp::Put {
                key: b"workspace/state.corrupt".to_vec(),
                value: bad,
            });
        }
        ops.push(StorageWriteOp::Put {
            key: KV_KEY_STATE_BLOB.to_vec(),
            value: default_bytes,
        });
        ops.extend(metadata_write_ops(&default_state, *generation, checksum));
        backend.commit_batch(namespace, &ops)?;
        Ok(default_state)
    }

    #[inline]
    pub fn backend(&self) -> &B {
        &self.backend
    }

    #[inline]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        true
    }

    #[inline]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[inline]
    pub fn state_file_path(&self) -> Option<&Path> {
        Some(&self.state_file_path)
    }

    #[inline]
    pub fn user_frame0_path(&self) -> &Path {
        &self.frame0_path
    }

    #[inline]
    pub fn initial_state(&self) -> &WorkspaceState {
        &self.initial_state
    }

    #[inline]
    pub fn recovery_stats(&self) -> PersistRecoveryStats {
        self.recovery
    }

    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Atomically persists `state` and workspace metadata into the underlying [`StorageBackend`].
    pub fn save(&mut self, state: &WorkspaceState) -> Result<PersistOutcome, PersistError> {
        let bytes = state.to_bytes();
        let byte_len = StateByteLen(bytes.len());
        let payload_checksum = xxh64(&bytes, 0);
        let next_gen = self.generation.saturating_add(1);
        let mut ops = Vec::with_capacity(5);
        ops.push(StorageWriteOp::Put {
            key: KV_KEY_STATE_BLOB.to_vec(),
            value: bytes,
        });
        ops.extend(metadata_write_ops(state, next_gen, payload_checksum));
        self.backend.commit_batch(&self.namespace, &ops)?;
        self.generation = next_gen;
        Ok(PersistOutcome {
            generation: next_gen,
            byte_len,
            payload_checksum,
        })
    }

    /// Reads and decodes the latest committed `WorkspaceState` from the KV backend.
    pub fn load_state(&self) -> Result<WorkspaceState, PersistError> {
        let Some(bytes) = self.backend.get(&self.namespace, KV_KEY_STATE_BLOB)? else {
            return Ok(WorkspaceState::default());
        };
        WorkspaceState::from_bytes(&bytes)
            .ok_or(PersistError::CorruptState("WorkspaceState snapshot v4 decode failed"))
    }

    /// Reads a workspace metadata entry from the underlying [`StorageBackend`].
    pub fn meta_get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, PersistError> {
        Ok(self.backend.get(&self.namespace, key)?)
    }

    /// Persists an application metadata KV entry in the underlying [`StorageBackend`].
    pub fn meta_put(&mut self, key: &[u8], value: &[u8]) -> Result<(), PersistError> {
        Ok(self.backend.put(&self.namespace, key, value)?)
    }

    /// Prefix-scans metadata entries in the underlying [`StorageBackend`].
    pub fn meta_scan_prefix(
        &self,
        prefix: &[u8],
        limit: u32,
    ) -> Result<Vec<StorageEntry>, PersistError> {
        Ok(self.backend.scan_prefix(&self.namespace, prefix, limit)?)
    }

    /// Clears persisted state and metadata entries from the underlying [`StorageBackend`].
    pub fn reset(&mut self) -> Result<(), PersistError> {
        let ops = reset_write_ops();
        self.backend.commit_batch(&self.namespace, &ops)?;
        self.generation = 0;
        self.initial_state = WorkspaceState::default();
        Ok(())
    }
}
