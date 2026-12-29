//! Embedded crash-safe binary key-value store for persistent application state, offline caches,
//! and structured local records. Each namespace uses an append-only write-ahead log (WAL) with
//! per-record checksums, torn-tail recovery, atomic batches, ordered prefix scans, and on-demand
//! compaction. For credentials or secrets, use `nativeview-secure-store` instead.
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_storage::{KvStore, StorageError};
//!
//! fn main() -> Result<(), StorageError> {
//!     let mut store = KvStore::in_memory();
//!     store.put(b"settings:theme", b"dark")?;
//!     assert_eq!(store.get(b"settings:theme")?.as_deref(), Some(b"dark".as_slice()));
//!     Ok(())
//! }
//! ```
//!
//! For multi-namespace persistence on disk, use [`NativeStorage::with_root_dir`] via
//! [`StorageBackend`]; for headless tests, use [`MemoryStorage`].
//!
//! ## Platforms
//!
//! - **iOS, macOS, Android, Windows, Linux:** [`NativeStorage`] / [`KvStore`] (`.nv-wal` on disk)
//! - **Web (WASM):** `nativeview-storage-web` (`BrowserStorage` over `window.localStorage`)
//! - **Apple / Android / C++20 / Dart & Flutter:** Native and Direct-FFI host bindings in `packages/modules/storage/`
//! - **Tests:** [`MemoryStorage`] / [`KvStore::in_memory`]
//!
//! ## Guides
//!
//! See the [Storage module guides](https://nativeview.org/docs/modules/storage) for setup,
//! cross-platform backend selection, atomic batches, prefix scans, compaction, and host bindings.

#[macro_use]
pub mod spec;

pub mod backend;
#[cfg(not(target_arch = "wasm32"))]
pub mod backup;
pub mod channel;
pub mod cookies;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod direct;
pub mod engine;
pub mod object_store;
#[cfg(not(target_arch = "wasm32"))]
pub mod runtime_service;
pub mod session;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
mod wal;

use core::fmt;

use nativeview_codec::{CodecError, DEFAULT_MAX_ITEMS};

pub use backend::{MemoryStorage, NativeStorage, StorageBackend};
#[cfg(not(target_arch = "wasm32"))]
pub use backup::{
    apple_info_plist_exclude_from_backup, is_excluded_from_backup, set_excluded_from_backup,
    APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP,
};
pub use channel::{
    validate_broadcast_payload_len, validate_channel_name, BroadcastChannel, BroadcastEndpointId,
    BroadcastMessage, BroadcastPayload, BroadcastSubscription, LocalBroadcastHub,
    MAX_BROADCAST_PAYLOAD_BYTES, MAX_CHANNEL_NAME_LEN,
};
pub use cookies::{
    cookie_path_matches, decode_cookie_value, encode_cookie_value, format_http_date,
    parse_cookie_header, serialize_set_cookie, validate_cookie_name, validate_cookie_options,
    CookieBackend, CookieJar, CookieOptions, CookieOrigin, SameSite,
    DEFAULT_MAX_COOKIES_PER_ORIGIN, MAX_COOKIE_BYTES,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    register_storage_devtools_plugin, storage_devtools_plugin, StorageDevToolsTarget,
    STORAGE_DEVTOOLS_PLUGIN_ID,
};
pub use direct::{storage_error_to_status, DirectStorageEngine};
pub use engine::{KvStore, KvStoreManager};
pub use object_store::{
    prefix_upper_bound, validate_multi_batch, AsyncObjectStore, DurableObjectStore,
    MemoryObjectStore, StorageFuture, StoreWriteOp,
};
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    register_storage_direct_service, storage_runtime_service, unregister_storage_direct_service,
    wire_to_direct_storage_service, StorageRuntimeServiceHandle, StorageRuntimeServiceOps,
};
pub use session::SessionStorage;
pub use spec::{
    default_execute_storage_batch, StorageBatch, StorageBatchIter, StorageBatchOpRef,
    StorageHybrid, NV_MOD_STORAGE_METHOD_DELETE, NV_MOD_STORAGE_METHOD_GET,
    NV_MOD_STORAGE_METHOD_PUT, NV_MOD_STORAGE_SCHEMA_HASH, NV_MOD_STORAGE_SERVICE_ID,
};
pub use wal::{
    STORAGE_WAL_COMMIT_MARKER, STORAGE_WAL_FILE_EXT, STORAGE_WAL_HEADER_LEN, STORAGE_WAL_MAGIC,
    STORAGE_WAL_VERSION,
};

/// Maximum allowed namespace identifier length in bytes.
pub const MAX_NAMESPACE_LEN: usize = 128;
/// Maximum allowed key length in bytes (64 KiB).
pub const MAX_KEY_LEN: usize = 64 * 1024;
/// Maximum allowed value length in bytes (16 MiB).
pub const MAX_VALUE_LEN: usize = 16 * 1024 * 1024;
/// Maximum number of operations permitted in a single atomic batch or prefix scan.
pub const MAX_BATCH_OPS: usize = DEFAULT_MAX_ITEMS;

/// Error returned by [`KvStore`], [`KvStoreManager`], and [`StorageBackend`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    /// Caller supplied an invalid namespace, key, value, prefix, or batch.
    InvalidArg(String),
    /// Underlying filesystem or browser storage I/O error.
    Io(String),
    /// Underlying storage capacity or browser `localStorage` quota was exceeded.
    QuotaExceeded(String),
    /// Storage backend is unavailable (e.g. private browsing, sandboxed iframe, or headless worker).
    Unavailable(String),
    /// Corrupt or malformed storage WAL header or record payload.
    Corrupt(String),
    /// Internal storage manager failure.
    Internal(String),
}

pub(crate) fn check_storage_available(unavailable: &Option<String>) -> Result<(), StorageError> {
    if let Some(reason) = unavailable {
        return Err(StorageError::Unavailable(reason.clone()));
    }
    Ok(())
}

impl From<std::io::Error> for StorageError {
    #[inline]
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

impl From<CodecError> for StorageError {
    #[inline]
    fn from(err: CodecError) -> Self {
        Self::Corrupt(err.to_string())
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArg(msg) => write!(f, "invalid storage argument: {msg}"),
            Self::Io(msg) => write!(f, "storage I/O error: {msg}"),
            Self::QuotaExceeded(msg) => write!(f, "storage quota exceeded: {msg}"),
            Self::Unavailable(msg) => write!(f, "storage unavailable: {msg}"),
            Self::Corrupt(msg) => write!(f, "corrupt storage WAL log: {msg}"),
            Self::Internal(msg) => write!(f, "internal storage error: {msg}"),
        }
    }
}

impl std::error::Error for StorageError {}

/// Single mutation operation inside an atomic [`KvStore::commit_batch`] /
/// [`StorageBackend::commit_batch`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageWriteOp {
    Put { key: Vec<u8>, value: Vec<u8> },
    Delete { key: Vec<u8> },
}

/// Key/value pair returned by [`KvStore::scan_prefix`] / [`StorageBackend::scan_prefix`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageEntry {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
}

/// Metadata returned when opening or recovering a storage namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageOpenInfo {
    pub key_count: u64,
    pub log_bytes: u64,
    pub recovered_torn_tail: bool,
}

/// Statistics returned by [`KvStore::compact`] / [`StorageBackend::compact`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactStats {
    pub live_keys: u64,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

fn is_windows_reserved_name(stem: &str) -> bool {
    let b = stem.as_bytes();
    match b.len() {
        3 => {
            let up = [
                b[0].to_ascii_uppercase(),
                b[1].to_ascii_uppercase(),
                b[2].to_ascii_uppercase(),
            ];
            matches!(&up, b"CON" | b"PRN" | b"AUX" | b"NUL")
        }
        4 => {
            let up = [
                b[0].to_ascii_uppercase(),
                b[1].to_ascii_uppercase(),
                b[2].to_ascii_uppercase(),
            ];
            matches!(&up, b"COM" | b"LPT") && matches!(b[3], b'1'..=b'9')
        }
        _ => false,
    }
}

/// Validates a storage namespace name (cross-platform safe single filename component, no
/// traversal, no trailing `.`, and no Windows reserved device names).
pub fn validate_namespace(namespace: &str) -> Result<(), StorageError> {
    if namespace.is_empty() || namespace.len() > MAX_NAMESPACE_LEN {
        return Err(StorageError::InvalidArg(format!(
            "storage namespace length must be 1..={MAX_NAMESPACE_LEN}"
        )));
    }
    if namespace == "." || namespace == ".." || namespace.contains("..") {
        return Err(StorageError::InvalidArg(
            "storage namespace must not contain path traversal segments".into(),
        ));
    }
    if namespace.ends_with('.') {
        return Err(StorageError::InvalidArg(
            "storage namespace must not end with '.'".into(),
        ));
    }
    if !namespace
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(StorageError::InvalidArg(
            "storage namespace must contain only ASCII [A-Za-z0-9._-]".into(),
        ));
    }
    let stem = namespace.split('.').next().unwrap_or(namespace);
    if is_windows_reserved_name(stem) {
        return Err(StorageError::InvalidArg(format!(
            "storage namespace '{namespace}' uses a Windows reserved device name"
        )));
    }
    Ok(())
}

/// Validates a non-empty binary KV key.
pub fn validate_key(key: &[u8]) -> Result<(), StorageError> {
    if key.is_empty() {
        return Err(StorageError::InvalidArg(
            "storage key must not be empty".into(),
        ));
    }
    if key.len() > MAX_KEY_LEN {
        return Err(StorageError::InvalidArg(format!(
            "storage key exceeds maximum length of {MAX_KEY_LEN} bytes"
        )));
    }
    Ok(())
}

/// Validates a binary KV value slice.
pub fn validate_value(value: &[u8]) -> Result<(), StorageError> {
    if value.len() > MAX_VALUE_LEN {
        return Err(StorageError::InvalidArg(format!(
            "storage value exceeds maximum length of {MAX_VALUE_LEN} bytes"
        )));
    }
    Ok(())
}

/// Validates every write operation in a batch prior to execution.
pub fn validate_batch(ops: &[StorageWriteOp]) -> Result<(), StorageError> {
    if ops.len() > MAX_BATCH_OPS {
        return Err(StorageError::InvalidArg(format!(
            "storage batch length {} exceeds limit {MAX_BATCH_OPS}",
            ops.len()
        )));
    }
    for op in ops {
        match op {
            StorageWriteOp::Put { key, value } => {
                validate_key(key)?;
                validate_value(value)?;
            }
            StorageWriteOp::Delete { key } => {
                validate_key(key)?;
            }
        }
    }
    Ok(())
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;

    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;

    #[doc = include_str!("../docs/batches-scans-and-compaction.mdx")]
    pub struct BatchesScansAndCompactionMdx;

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub struct TestingAndPlatformsMdx;
}
