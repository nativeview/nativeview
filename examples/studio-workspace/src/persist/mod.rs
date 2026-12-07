//! Crash-atomic local-first binary persistence for **Aether Workspace**.
//!
//! - On native targets, [`WorkspaceStore`] pairs [`nativeview_engine::StateFile`] (`state.nv`) and
//!   [`nativeview_engine::Frame0File`] (`frame0.nv02`) with [`nativeview_storage::NativeStorage`]
//!   (`studio_meta.nvwal`) for crash-safe binary workspace metadata KV persistence.
//! - On `wasm32`, [`WorkspaceStore`] persists both full `WorkspaceState` snapshots and structured
//!   workspace metadata directly into browser `window.localStorage` via
//!   [`nativeview_storage_web::BrowserStorage`] ([`KvWorkspaceStore`]).

mod kv;

use std::fmt;

use nativeview_engine::{DEFAULT_FRAME0_FILE_NAME, DEFAULT_STATE_FILE_NAME, PersistenceError};
pub use nativeview_engine::{
    StateRecoveryStats as PersistRecoveryStats, StateSaveOutcome as PersistOutcome,
};
use nativeview_storage::StorageError;

use crate::state::WORKSPACE_SNAPSHOT_VERSION;

pub use kv::{KvWorkspaceStore, namespace_from_path};

/// Opt-in environment variable enabling local-first persistence for `StudioWorkspaceModule`.
pub const STUDIO_PERSIST_ENV_VAR: &str = "NV_STUDIO_DATA_DIR";

/// Default storage namespace used by browser `localStorage` persistence on `wasm32`.
pub const STUDIO_BROWSER_STORAGE_NAMESPACE: &str = "studio_workspace";

/// WAL namespace used on native targets alongside `state.nv` (`studio_meta.nvwal`).
pub const KV_META_NAMESPACE: &str = "studio_meta";

/// Binary KV key storing the latest serialized `WorkspaceState` snapshot on KV-backed stores.
pub const KV_KEY_STATE_BLOB: &[u8] = b"workspace/state";

/// Binary KV key storing the persisted save generation (`u64` LE).
pub const KV_KEY_GENERATION: &[u8] = b"meta/generation";

/// Binary KV key storing the persisted schema version (`u32` LE).
pub const KV_KEY_SCHEMA_VERSION: &[u8] = b"meta/schema_version";

/// Binary KV key storing the active view title UTF-8 bytes.
pub const KV_KEY_ACTIVE_VIEW: &[u8] = b"meta/active_view";

/// Binary KV key storing the XXH64 checksum of the latest snapshot payload (`u64` LE).
pub const KV_KEY_CHECKSUM: &[u8] = b"meta/checksum";

/// Crash-atomic `StateFile` name inside a workspace data directory.
pub const STATE_FILE_NAME: &str = DEFAULT_STATE_FILE_NAME;

/// Per-user Frame-0 `NV02` keyframe file name inside a workspace data directory.
pub const USER_FRAME0_FILE_NAME: &str = DEFAULT_FRAME0_FILE_NAME;

/// Application schema version embedded in Studio `state.nv`, `frame0.nv02`, and KV metadata.
pub const STUDIO_SNAPSHOT_SCHEMA_VERSION: u32 = WORKSPACE_SNAPSHOT_VERSION as u32;

/// Durability configuration for [`WorkspaceStore`] (durable `sync_on_save: true` by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistConfig {
    pub sync_on_save: bool,
}

impl Default for PersistConfig {
    fn default() -> Self {
        Self { sync_on_save: true }
    }
}

/// Persistence error surfaced by [`WorkspaceStore`] operations.
#[derive(Debug)]
pub enum PersistError {
    Io(std::io::Error),
    Persistence(PersistenceError),
    Storage(StorageError),
    CorruptState(&'static str),
}

impl fmt::Display for PersistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "persistence I/O error: {err}"),
            Self::Persistence(err) => write!(f, "state file error: {err}"),
            Self::Storage(err) => write!(f, "storage backend error: {err}"),
            Self::CorruptState(msg) => write!(f, "corrupt workspace state: {msg}"),
        }
    }
}

impl std::error::Error for PersistError {}

impl From<std::io::Error> for PersistError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<PersistenceError> for PersistError {
    fn from(value: PersistenceError) -> Self {
        Self::Persistence(value)
    }
}

impl From<StorageError> for PersistError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::path::{Path, PathBuf};

    use nativeview_abi::xxh64;
    use nativeview_engine::{Frame0File, Frame0Footer, Frame0Meta, Frame0Miss, StateFile};
    use nativeview_storage::{
        NativeStorage, STORAGE_WAL_FILE_EXT, StorageBackend, StorageEntry, StorageError,
        StorageWriteOp,
    };
    use nativeview_store::NodeStore;

    use crate::state::WorkspaceState;

    use super::kv::metadata_write_ops;
    use super::{
        KV_KEY_ACTIVE_VIEW, KV_KEY_CHECKSUM, KV_KEY_GENERATION, KV_KEY_SCHEMA_VERSION,
        KV_META_NAMESPACE, PersistConfig, PersistError, PersistOutcome, PersistRecoveryStats,
        STATE_FILE_NAME, STUDIO_PERSIST_ENV_VAR, STUDIO_SNAPSHOT_SCHEMA_VERSION,
        USER_FRAME0_FILE_NAME,
    };

    /// Crash-atomic local-first binary store backed by [`StateFile`] (`state.nv`),
    /// [`Frame0File`] (`frame0.nv02`), and [`NativeStorage`] (`studio_meta.nvwal`).
    pub struct WorkspaceStore {
        dir: PathBuf,
        state_file: StateFile,
        meta_storage: NativeStorage,
        frame0_path: PathBuf,
        initial_state: WorkspaceState,
        recovery: PersistRecoveryStats,
    }

    impl WorkspaceStore {
        pub fn open(dir: impl AsRef<Path>) -> Result<Self, PersistError> {
            Self::open_with_config(dir, PersistConfig::default())
        }

        pub fn open_from_env() -> Option<Result<Self, PersistError>> {
            let raw = std::env::var_os(STUDIO_PERSIST_ENV_VAR)?;
            if raw.is_empty() {
                return None;
            }
            Some(Self::open(PathBuf::from(raw)))
        }

        pub fn open_with_config(
            dir: impl AsRef<Path>,
            config: PersistConfig,
        ) -> Result<Self, PersistError> {
            let dir = dir.as_ref().to_path_buf();
            std::fs::create_dir_all(&dir)?;
            let state_path = dir.join(STATE_FILE_NAME);
            let frame0_path = dir.join(USER_FRAME0_FILE_NAME);

            let mut state_file = StateFile::open_with_sync(
                &state_path,
                STUDIO_SNAPSHOT_SCHEMA_VERSION,
                config.sync_on_save,
            )?;
            let mut recovery = state_file.recovery_stats();

            let initial_state = match state_file.load()? {
                Some(bytes) => match WorkspaceState::from_bytes(&bytes) {
                    Some(decoded) => decoded,
                    None => {
                        state_file.quarantine_corrupt()?;
                        recovery = state_file.recovery_stats();
                        let default_state = WorkspaceState::default();
                        let _ = state_file.save(&default_state.to_bytes())?;
                        default_state
                    }
                },
                None => WorkspaceState::default(),
            };

            let meta_storage = open_or_recover_meta_storage(&dir, &initial_state, state_file.generation())?;

            Ok(Self {
                dir,
                state_file,
                meta_storage,
                frame0_path,
                initial_state,
                recovery,
            })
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
            self.state_file.path()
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
            self.state_file.generation()
        }

        /// Crash-atomically persists `state` into `state.nv` and commits metadata into `studio_meta.nvwal`.
        pub fn save(&mut self, state: &WorkspaceState) -> Result<PersistOutcome, PersistError> {
            let outcome = self.state_file.save(&state.to_bytes())?;
            let meta_ops = metadata_write_ops(state, outcome.generation, outcome.payload_checksum);
            self.meta_storage
                .commit_batch(KV_META_NAMESPACE, &meta_ops)?;
            Ok(outcome)
        }

        /// Crash-atomically persists `state` (`state.nv`), WAL metadata, and a Frame-0 `NV02` keyframe.
        pub fn save_checkpoint(
            &mut self,
            state: &WorkspaceState,
            store: &NodeStore,
            meta: Frame0Meta,
        ) -> Result<(PersistOutcome, Frame0Footer), PersistError> {
            let outcome = self.save(state)?;
            let footer = Frame0File::save(&self.frame0_path, store, meta)?;
            Ok((outcome, footer))
        }

        /// Reads and validates the cached `frame0.nv02` keyframe if present.
        pub fn load_frame0(
            &self,
            expected: Frame0Meta,
        ) -> Result<(Frame0Footer, Vec<u8>), Frame0Miss> {
            Frame0File::read_and_validate(&self.frame0_path, expected)
        }

        /// Decodes the latest committed `WorkspaceState` from `StateFile`'s validated cache.
        pub fn load_state(&self) -> Result<WorkspaceState, PersistError> {
            let Some(bytes) = self.state_file.load()? else {
                return Ok(WorkspaceState::default());
            };
            WorkspaceState::from_bytes(&bytes)
                .ok_or(PersistError::CorruptState("WorkspaceState snapshot v4 decode failed"))
        }

        /// Reads a workspace metadata entry from the crash-safe `studio_meta.nvwal` KV store.
        pub fn meta_get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, PersistError> {
            Ok(self.meta_storage.get(KV_META_NAMESPACE, key)?)
        }

        /// Persists an application metadata KV entry in `studio_meta.nvwal`.
        pub fn meta_put(&mut self, key: &[u8], value: &[u8]) -> Result<(), PersistError> {
            Ok(self.meta_storage.put(KV_META_NAMESPACE, key, value)?)
        }

        /// Prefix-scans metadata entries in `studio_meta.nvwal`.
        pub fn meta_scan_prefix(
            &self,
            prefix: &[u8],
            limit: u32,
        ) -> Result<Vec<StorageEntry>, PersistError> {
            Ok(self
                .meta_storage
                .scan_prefix(KV_META_NAMESPACE, prefix, limit)?)
        }

        /// Resets persisted state, WAL metadata, and deletes any cached `frame0.nv02`.
        pub fn reset(&mut self) -> Result<(), PersistError> {
            self.state_file.reset()?;
            self.meta_storage.commit_batch(
                KV_META_NAMESPACE,
                &[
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
                ],
            )?;
            match std::fs::remove_file(&self.frame0_path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(PersistError::Io(e)),
            }
            self.initial_state = WorkspaceState::default();
            Ok(())
        }
    }

    fn open_or_recover_meta_storage(
        dir: &Path,
        initial_state: &WorkspaceState,
        generation: u64,
    ) -> Result<NativeStorage, PersistError> {
        let storage = NativeStorage::with_root_dir(dir);
        match storage.open(KV_META_NAMESPACE) {
            Ok(_) => Ok(storage),
            Err(StorageError::Corrupt(_)) => {
                let wal_path = dir.join(format!("{KV_META_NAMESPACE}.{STORAGE_WAL_FILE_EXT}"));
                let corrupt_path =
                    dir.join(format!("{KV_META_NAMESPACE}.{STORAGE_WAL_FILE_EXT}.corrupt"));
                if let Err(err) = std::fs::rename(&wal_path, &corrupt_path)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    let _ = std::fs::remove_file(&wal_path);
                }
                let recovered = NativeStorage::with_root_dir(dir);
                let _ = recovered.open(KV_META_NAMESPACE)?;
                if generation > 0 {
                    let checksum = xxh64(&initial_state.to_bytes(), 0);
                    let meta_ops = metadata_write_ops(initial_state, generation, checksum);
                    recovered.commit_batch(KV_META_NAMESPACE, &meta_ops)?;
                }
                Ok(recovered)
            }
            Err(err) => Err(PersistError::Storage(err)),
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::path::{Path, PathBuf};

    use nativeview_engine::{Frame0Footer, Frame0Meta, Frame0Miss};
    use nativeview_storage::{StorageBackend, StorageEntry};
    use nativeview_storage_web::BrowserStorage;
    use nativeview_store::NodeStore;

    use crate::state::WorkspaceState;

    use super::kv::reset_write_ops;
    use super::{
        KvWorkspaceStore, PersistConfig, PersistError, PersistOutcome, PersistRecoveryStats,
        STUDIO_BROWSER_STORAGE_NAMESPACE, namespace_from_path,
    };

    /// Browser `localStorage`-backed workspace store powered by [`BrowserStorage`].
    pub struct WorkspaceStore {
        inner: KvWorkspaceStore<BrowserStorage>,
    }

    impl WorkspaceStore {
        pub fn open(dir: impl AsRef<Path>) -> Result<Self, PersistError> {
            Self::open_with_config(dir, PersistConfig::default())
        }

        pub fn open_from_env() -> Option<Result<Self, PersistError>> {
            let search = web_sys::window()
                .and_then(|w| w.location().search().ok())
                .unwrap_or_default();
            let trimmed = search.trim_start_matches('?');
            let mut reset_requested = false;
            for pair in trimmed.split('&') {
                let Some((k, v)) = pair.split_once('=') else {
                    continue;
                };
                if k == "reset" && (v == "1" || v.eq_ignore_ascii_case("true")) {
                    reset_requested = true;
                } else if (k == "ssr" && (v == "1" || v.eq_ignore_ascii_case("true")))
                    || (matches!(k, "pair" | "sync" | "wt") && !v.trim().is_empty())
                {
                    return None;
                }
            }
            let backend = BrowserStorage::new();
            if reset_requested {
                if let Err(err) = backend
                    .open(STUDIO_BROWSER_STORAGE_NAMESPACE)
                    .and_then(|_| {
                        backend.commit_batch(STUDIO_BROWSER_STORAGE_NAMESPACE, &reset_write_ops())
                    })
                {
                    return Some(Err(PersistError::Storage(err)));
                }
            }
            Some(
                KvWorkspaceStore::open_with_backend(
                    backend,
                    STUDIO_BROWSER_STORAGE_NAMESPACE,
                    PathBuf::from(STUDIO_BROWSER_STORAGE_NAMESPACE),
                )
                .map(|inner| Self { inner }),
            )
        }

        pub fn open_with_config(
            dir: impl AsRef<Path>,
            _config: PersistConfig,
        ) -> Result<Self, PersistError> {
            let dir = dir.as_ref().to_path_buf();
            let namespace = namespace_from_path(&dir);
            let inner =
                KvWorkspaceStore::open_with_backend(BrowserStorage::new(), namespace, dir)?;
            Ok(Self { inner })
        }

        #[inline]
        pub fn is_enabled(&self) -> bool {
            self.inner.is_enabled()
        }

        #[inline]
        pub fn dir(&self) -> &Path {
            self.inner.dir()
        }

        #[inline]
        pub fn state_file_path(&self) -> Option<&Path> {
            self.inner.state_file_path()
        }

        #[inline]
        pub fn user_frame0_path(&self) -> &Path {
            self.inner.user_frame0_path()
        }

        #[inline]
        pub fn initial_state(&self) -> &WorkspaceState {
            self.inner.initial_state()
        }

        #[inline]
        pub fn recovery_stats(&self) -> PersistRecoveryStats {
            self.inner.recovery_stats()
        }

        #[inline]
        pub fn generation(&self) -> u64 {
            self.inner.generation()
        }

        pub fn save(&mut self, state: &WorkspaceState) -> Result<PersistOutcome, PersistError> {
            self.inner.save(state)
        }

        pub fn save_checkpoint(
            &mut self,
            state: &WorkspaceState,
            _store: &NodeStore,
            meta: Frame0Meta,
        ) -> Result<(PersistOutcome, Frame0Footer), PersistError> {
            let outcome = self.inner.save(state)?;
            Ok((
                outcome,
                Frame0Footer {
                    node_count: 0,
                    flags: 0,
                    table_schema_hash: meta.table_schema_hash,
                    app_build_id: meta.app_build_id,
                    env_hash: meta.env_hash,
                    payload_xxh64: outcome.payload_checksum,
                },
            ))
        }

        #[inline]
        pub fn load_frame0(
            &self,
            _expected: Frame0Meta,
        ) -> Result<(Frame0Footer, Vec<u8>), Frame0Miss> {
            Err(Frame0Miss::NotFound)
        }

        pub fn load_state(&self) -> Result<WorkspaceState, PersistError> {
            self.inner.load_state()
        }

        pub fn meta_get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, PersistError> {
            self.inner.meta_get(key)
        }

        pub fn meta_put(&mut self, key: &[u8], value: &[u8]) -> Result<(), PersistError> {
            self.inner.meta_put(key, value)
        }

        pub fn meta_scan_prefix(
            &self,
            prefix: &[u8],
            limit: u32,
        ) -> Result<Vec<StorageEntry>, PersistError> {
            self.inner.meta_scan_prefix(prefix, limit)
        }

        pub fn reset(&mut self) -> Result<(), PersistError> {
            self.inner.reset()
        }
    }
}

pub use imp::WorkspaceStore;
