//! Browser `wasm32` leaf for `nativeview-storage` implementing:
//! - [`BrowserStorage`] over `window.localStorage`
//! - [`BrowserSessionStorage`] over `window.sessionStorage`
//! - [`BrowserCookieStore`] over `document.cookie`
//! - [`BrowserIndexedDb`] transactional [`nativeview_storage::AsyncObjectStore`] over `IndexedDB`
//! - [`BrowserBroadcastChannel`] over native `BroadcastChannel` with `storage`-event fallback
//!
//! All browser bindings use zero-`web-sys` `wasm_bindgen(inline_js)` bridges and fall back to
//! deterministic in-memory implementations on non-`wasm32` hosts so portable app code and host
//! tests share one surface.

pub mod channel;
pub mod codec;
pub mod cookies;
pub mod driver;
pub mod indexed_db;
#[cfg(target_arch = "wasm32")]
mod js;

use nativeview_storage::StorageBackend as _;

pub use channel::{
    BroadcastTransport, BrowserBroadcastChannel, BrowserBroadcastSubscription,
};
pub use codec::{
    decode_storage_key, decode_storage_value, encode_namespace_prefix, encode_scan_prefix,
    encode_storage_key, encode_storage_value, DEFAULT_STORAGE_KEY_PREFIX, VALUE_ENVELOPE_PREFIX,
};
pub use cookies::BrowserCookieStore;
pub use driver::{DriverError, KeyValueDriver, LocalStorageBackend, MemoryKeyValueDriver};
pub use indexed_db::BrowserIndexedDb;
#[cfg(target_arch = "wasm32")]
pub use js::{BrowserLocalStorageDriver, BrowserSessionStorageDriver};

/// Default key prefix scoping all `BrowserSessionStorage` entries inside `window.sessionStorage`.
pub const DEFAULT_SESSION_KEY_PREFIX: &str = "nv:session:v1:";

/// Browser persistent storage backend: backed by `window.localStorage` on `wasm32`, and by an
/// in-memory [`MemoryKeyValueDriver`] on native targets so host tests exercise the exact framing
/// and codec path.
#[cfg(target_arch = "wasm32")]
pub struct BrowserStorage {
    inner: LocalStorageBackend<BrowserLocalStorageDriver>,
}

/// Browser persistent storage backend: backed by `window.localStorage` on `wasm32`, and by an
/// in-memory [`MemoryKeyValueDriver`] on native targets so host tests exercise the exact framing
/// and codec path.
#[cfg(not(target_arch = "wasm32"))]
pub struct BrowserStorage {
    inner: LocalStorageBackend<MemoryKeyValueDriver>,
}

impl Default for BrowserStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserStorage {
    /// Creates a [`BrowserStorage`] using [`DEFAULT_STORAGE_KEY_PREFIX`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_prefix(DEFAULT_STORAGE_KEY_PREFIX)
    }

    /// Creates a [`BrowserStorage`] scoped under a custom key prefix.
    #[must_use]
    pub fn with_prefix(key_prefix: impl Into<String>) -> Self {
        #[cfg(target_arch = "wasm32")]
        let inner =
            LocalStorageBackend::with_driver_and_prefix(BrowserLocalStorageDriver, key_prefix);
        #[cfg(not(target_arch = "wasm32"))]
        let inner =
            LocalStorageBackend::with_driver_and_prefix(MemoryKeyValueDriver::new(), key_prefix);
        Self { inner }
    }

    /// Returns the configured key prefix.
    #[must_use]
    pub fn key_prefix(&self) -> &str {
        self.inner.key_prefix()
    }

    /// Removes every entry stored under `namespace`.
    pub fn clear_namespace(&self, namespace: &str) -> Result<(), nativeview_storage::StorageError> {
        self.inner.clear_namespace(namespace)
    }
}

/// Browser tab-session storage backend: backed by `window.sessionStorage` on `wasm32`, and by an
/// in-memory [`MemoryKeyValueDriver`] on native targets.
#[cfg(target_arch = "wasm32")]
pub struct BrowserSessionStorage {
    inner: LocalStorageBackend<BrowserSessionStorageDriver>,
}

/// Browser tab-session storage backend: backed by `window.sessionStorage` on `wasm32`, and by an
/// in-memory [`MemoryKeyValueDriver`] on native targets.
#[cfg(not(target_arch = "wasm32"))]
pub struct BrowserSessionStorage {
    inner: LocalStorageBackend<MemoryKeyValueDriver>,
}

impl Default for BrowserSessionStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserSessionStorage {
    /// Creates a [`BrowserSessionStorage`] using [`DEFAULT_SESSION_KEY_PREFIX`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_prefix(DEFAULT_SESSION_KEY_PREFIX)
    }

    /// Creates a [`BrowserSessionStorage`] scoped under a custom key prefix.
    #[must_use]
    pub fn with_prefix(key_prefix: impl Into<String>) -> Self {
        #[cfg(target_arch = "wasm32")]
        let inner =
            LocalStorageBackend::with_driver_and_prefix(BrowserSessionStorageDriver, key_prefix);
        #[cfg(not(target_arch = "wasm32"))]
        let inner =
            LocalStorageBackend::with_driver_and_prefix(MemoryKeyValueDriver::new(), key_prefix);
        Self { inner }
    }

    /// Returns the configured key prefix.
    #[must_use]
    pub fn key_prefix(&self) -> &str {
        self.inner.key_prefix()
    }

    /// Reads a UTF-8 string value from `(namespace, key)`.
    pub fn get_str(
        &self,
        namespace: &str,
        key: &str,
    ) -> Result<Option<String>, nativeview_storage::StorageError> {
        match self.inner.get(namespace, key.as_bytes())? {
            Some(bytes) => String::from_utf8(bytes).map(Some).map_err(|err| {
                nativeview_storage::StorageError::Corrupt(format!(
                    "invalid UTF-8 sessionStorage value: {err}"
                ))
            }),
            None => Ok(None),
        }
    }

    /// Writes a UTF-8 string value into `(namespace, key)`.
    pub fn put_str(
        &self,
        namespace: &str,
        key: &str,
        value: &str,
    ) -> Result<(), nativeview_storage::StorageError> {
        self.inner.put(namespace, key.as_bytes(), value.as_bytes())
    }

    /// Removes a UTF-8 string key from `namespace`, returning `true` if it existed.
    pub fn remove_str(
        &self,
        namespace: &str,
        key: &str,
    ) -> Result<bool, nativeview_storage::StorageError> {
        self.inner.delete(namespace, key.as_bytes())
    }

    /// Removes every entry stored under `namespace`.
    pub fn clear_namespace(&self, namespace: &str) -> Result<(), nativeview_storage::StorageError> {
        self.inner.clear_namespace(namespace)
    }
}

macro_rules! impl_browser_storage_backend {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl nativeview_storage::StorageBackend for $ty {
                fn open(
                    &self,
                    namespace: &str,
                ) -> Result<nativeview_storage::StorageOpenInfo, nativeview_storage::StorageError> {
                    self.inner.open(namespace)
                }

                fn get(
                    &self,
                    namespace: &str,
                    key: &[u8],
                ) -> Result<Option<Vec<u8>>, nativeview_storage::StorageError> {
                    self.inner.get(namespace, key)
                }

                fn put(
                    &self,
                    namespace: &str,
                    key: &[u8],
                    value: &[u8],
                ) -> Result<(), nativeview_storage::StorageError> {
                    self.inner.put(namespace, key, value)
                }

                fn delete(
                    &self,
                    namespace: &str,
                    key: &[u8],
                ) -> Result<bool, nativeview_storage::StorageError> {
                    self.inner.delete(namespace, key)
                }

                fn scan_prefix(
                    &self,
                    namespace: &str,
                    prefix: &[u8],
                    limit: u32,
                ) -> Result<Vec<nativeview_storage::StorageEntry>, nativeview_storage::StorageError> {
                    self.inner.scan_prefix(namespace, prefix, limit)
                }

                fn scan_range(
                    &self,
                    namespace: &str,
                    start: Option<&[u8]>,
                    end: Option<&[u8]>,
                    limit: u32,
                ) -> Result<Vec<nativeview_storage::StorageEntry>, nativeview_storage::StorageError> {
                    self.inner.scan_range(namespace, start, end, limit)
                }

                fn count_prefix(
                    &self,
                    namespace: &str,
                    prefix: &[u8],
                ) -> Result<u64, nativeview_storage::StorageError> {
                    self.inner.count_prefix(namespace, prefix)
                }

                fn commit_batch(
                    &self,
                    namespace: &str,
                    ops: &[nativeview_storage::StorageWriteOp],
                ) -> Result<(), nativeview_storage::StorageError> {
                    self.inner.commit_batch(namespace, ops)
                }

                fn compact(
                    &self,
                    namespace: &str,
                ) -> Result<nativeview_storage::CompactStats, nativeview_storage::StorageError> {
                    self.inner.compact(namespace)
                }
            }
        )+
    };
}

impl_browser_storage_backend!(BrowserStorage, BrowserSessionStorage);
