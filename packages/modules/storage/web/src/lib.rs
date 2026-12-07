//! Browser `wasm32` leaf for `nativeview-storage` implementing [`nativeview_storage::StorageBackend`]
//! over `window.localStorage` via a zero-`web-sys` `wasm_bindgen(inline_js)` bridge.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod codec;
pub mod driver;
#[cfg(target_arch = "wasm32")]
mod js_storage;

pub use codec::{
    decode_storage_key, decode_storage_value, encode_namespace_prefix, encode_scan_prefix,
    encode_storage_key, encode_storage_value, DEFAULT_STORAGE_KEY_PREFIX, VALUE_ENVELOPE_PREFIX,
};
pub use driver::{DriverError, KeyValueDriver, LocalStorageBackend, MemoryKeyValueDriver};
#[cfg(target_arch = "wasm32")]
pub use js_storage::BrowserLocalStorageDriver;

/// Browser storage backend: backed by `window.localStorage` on `wasm32`, and by an in-memory
/// [`MemoryKeyValueDriver`] on native targets so host tests exercise the exact framing/codec path.
#[cfg(target_arch = "wasm32")]
pub struct BrowserStorage {
    inner: LocalStorageBackend<BrowserLocalStorageDriver>,
}

/// Browser storage backend: backed by `window.localStorage` on `wasm32`, and by an in-memory
/// [`MemoryKeyValueDriver`] on native targets so host tests exercise the exact framing/codec path.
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
        let inner = LocalStorageBackend::with_driver_and_prefix(
            BrowserLocalStorageDriver,
            key_prefix,
        );
        #[cfg(not(target_arch = "wasm32"))]
        let inner = LocalStorageBackend::with_driver_and_prefix(
            MemoryKeyValueDriver::new(),
            key_prefix,
        );
        Self { inner }
    }

    /// Returns the configured key prefix.
    #[must_use]
    pub fn key_prefix(&self) -> &str {
        self.inner.key_prefix()
    }
}

impl nativeview_storage::StorageBackend for BrowserStorage {
    fn open(&self, namespace: &str) -> Result<nativeview_storage::StorageOpenInfo, nativeview_storage::StorageError> {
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
