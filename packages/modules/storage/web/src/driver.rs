//! `KeyValueDriver` abstraction, host-testable `MemoryKeyValueDriver`, and `LocalStorageBackend`
//! implementing [`nativeview_storage::StorageBackend`].

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use nativeview_storage::{
    validate_batch, validate_namespace, CompactStats, StorageBackend, StorageEntry, StorageError,
    StorageOpenInfo, StorageWriteOp, MAX_BATCH_OPS,
};

use crate::codec::{
    decode_storage_key, decode_storage_value, encode_namespace_prefix, encode_scan_prefix,
    encode_storage_key, encode_storage_value, DEFAULT_STORAGE_KEY_PREFIX,
};

/// Typed failure surfaced by a string-keyed browser storage driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverError {
    /// Browser `localStorage` is absent or blocked (`SecurityError` / private mode / SSR worker).
    Unavailable(String),
    /// Browser `localStorage` rejected a write due to storage quota exhaustion.
    QuotaExceeded(String),
    /// Any other unexpected host storage error.
    Other(String),
}

impl From<DriverError> for StorageError {
    #[inline]
    fn from(err: DriverError) -> Self {
        match err {
            DriverError::Unavailable(msg) => Self::Unavailable(msg),
            DriverError::QuotaExceeded(msg) => Self::QuotaExceeded(msg),
            DriverError::Other(msg) => Self::Io(msg),
        }
    }
}

/// Low-level string key/value driver matching the Web Storage API (`window.localStorage`).
pub trait KeyValueDriver: Send + Sync {
    /// Verifies that the underlying storage is accessible.
    fn is_available(&self) -> Result<(), DriverError>;
    /// Reads the raw string stored at `key`, or `None` if absent.
    fn get_item(&self, key: &str) -> Result<Option<String>, DriverError>;
    /// Writes `value` at `key`, returning [`DriverError::QuotaExceeded`] when capacity is full.
    fn set_item(&self, key: &str, value: &str) -> Result<(), DriverError>;
    /// Removes `key` if present.
    fn remove_item(&self, key: &str) -> Result<(), DriverError>;
    /// Lists all keys currently stored whose string starts with `prefix`.
    fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>, DriverError>;
}

struct MemoryDriverState {
    map: BTreeMap<String, String>,
    max_bytes: Option<usize>,
    unavailable_reason: Option<String>,
}

impl MemoryDriverState {
    fn total_bytes(&self) -> usize {
        self.map.iter().map(|(k, v)| k.len() + v.len()).sum()
    }
}

/// Deterministic thread-safe in-memory [`KeyValueDriver`] with optional byte-quota enforcement and
/// availability fault injection for host unit tests.
pub struct MemoryKeyValueDriver {
    state: Mutex<MemoryDriverState>,
}

impl Default for MemoryKeyValueDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryKeyValueDriver {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryDriverState {
                map: BTreeMap::new(),
                max_bytes: None,
                unavailable_reason: None,
            }),
        }
    }

    /// Creates an in-memory driver enforcing a strict total UTF-8 byte cap across all keys+values.
    #[must_use]
    pub fn with_quota_bytes(max_bytes: usize) -> Self {
        Self {
            state: Mutex::new(MemoryDriverState {
                map: BTreeMap::new(),
                max_bytes: Some(max_bytes),
                unavailable_reason: None,
            }),
        }
    }

    /// Updates the simulated quota cap (`None` disables the cap).
    pub fn set_quota_bytes(&self, max_bytes: Option<usize>) {
        self.lock().max_bytes = max_bytes;
    }

    /// Simulates unavailable `localStorage` (e.g. `SecurityError` in private browsing) when `Some`.
    pub fn set_unavailable(&self, reason: Option<String>) {
        self.lock().unavailable_reason = reason;
    }

    /// Injects a raw string entry directly (useful for testing foreign keys and corrupt payloads).
    pub fn insert_raw(&self, key: impl Into<String>, value: impl Into<String>) {
        self.lock().map.insert(key.into(), value.into());
    }

    /// Returns a snapshot of all raw keys and values currently stored.
    #[must_use]
    pub fn snapshot_raw(&self) -> BTreeMap<String, String> {
        self.lock().map.clone()
    }

    fn lock(&self) -> MutexGuard<'_, MemoryDriverState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl KeyValueDriver for MemoryKeyValueDriver {
    fn is_available(&self) -> Result<(), DriverError> {
        if let Some(reason) = &self.lock().unavailable_reason {
            return Err(DriverError::Unavailable(reason.clone()));
        }
        Ok(())
    }

    fn get_item(&self, key: &str) -> Result<Option<String>, DriverError> {
        let guard = self.lock();
        if let Some(reason) = &guard.unavailable_reason {
            return Err(DriverError::Unavailable(reason.clone()));
        }
        Ok(guard.map.get(key).cloned())
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), DriverError> {
        let mut guard = self.lock();
        if let Some(reason) = &guard.unavailable_reason {
            return Err(DriverError::Unavailable(reason.clone()));
        }
        if let Some(cap) = guard.max_bytes {
            let old_len = guard
                .map
                .get(key)
                .map_or(0, |existing| key.len() + existing.len());
            let new_len = key.len() + value.len();
            let projected = guard.total_bytes().saturating_sub(old_len).saturating_add(new_len);
            if projected > cap {
                return Err(DriverError::QuotaExceeded(format!(
                    "simulated localStorage quota exceeded ({projected} > {cap} bytes)"
                )));
            }
        }
        guard.map.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove_item(&self, key: &str) -> Result<(), DriverError> {
        let mut guard = self.lock();
        if let Some(reason) = &guard.unavailable_reason {
            return Err(DriverError::Unavailable(reason.clone()));
        }
        guard.map.remove(key);
        Ok(())
    }

    fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>, DriverError> {
        let guard = self.lock();
        if let Some(reason) = &guard.unavailable_reason {
            return Err(DriverError::Unavailable(reason.clone()));
        }
        Ok(guard
            .map
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect())
    }
}

/// [`StorageBackend`] backed by a [`KeyValueDriver`] (browser `window.localStorage` on `wasm32`,
/// or [`MemoryKeyValueDriver`] on host).
pub struct LocalStorageBackend<D: KeyValueDriver> {
    driver: D,
    key_prefix: String,
}

impl<D: KeyValueDriver> LocalStorageBackend<D> {
    /// Wraps `driver` using [`DEFAULT_STORAGE_KEY_PREFIX`].
    #[must_use]
    pub fn with_driver(driver: D) -> Self {
        Self::with_driver_and_prefix(driver, DEFAULT_STORAGE_KEY_PREFIX)
    }

    /// Wraps `driver` using a custom key prefix.
    #[must_use]
    pub fn with_driver_and_prefix(driver: D, key_prefix: impl Into<String>) -> Self {
        Self {
            driver,
            key_prefix: key_prefix.into(),
        }
    }

    /// Borrows the underlying driver.
    #[must_use]
    pub fn driver(&self) -> &D {
        &self.driver
    }

    /// Returns the configured storage key prefix.
    #[must_use]
    pub fn key_prefix(&self) -> &str {
        &self.key_prefix
    }

    /// Removes every entry stored under `namespace`.
    pub fn clear_namespace(&self, namespace: &str) -> Result<(), StorageError> {
        let ns_prefix = encode_namespace_prefix(&self.key_prefix, namespace)?;
        self.driver.is_available()?;
        let keys = self.driver.keys_with_prefix(&ns_prefix)?;
        for full_key in keys {
            if decode_storage_key(&self.key_prefix, namespace, &full_key).is_some() {
                self.driver.remove_item(&full_key)?;
            }
        }
        Ok(())
    }

    fn namespace_stats(&self, namespace: &str) -> Result<(u64, u64), StorageError> {
        let ns_prefix = encode_namespace_prefix(&self.key_prefix, namespace)?;
        self.driver.is_available()?;
        let keys = self.driver.keys_with_prefix(&ns_prefix)?;
        let mut live_keys = 0u64;
        let mut bytes = 0u64;
        for full_key in keys {
            if decode_storage_key(&self.key_prefix, namespace, &full_key).is_none() {
                continue;
            }
            if let Some(raw_val) = self.driver.get_item(&full_key)? {
                live_keys = live_keys.saturating_add(1);
                bytes = bytes
                    .saturating_add(full_key.len() as u64)
                    .saturating_add(raw_val.len() as u64);
            }
        }
        Ok((live_keys, bytes))
    }
}

impl<D: KeyValueDriver> StorageBackend for LocalStorageBackend<D> {
    fn open(&self, namespace: &str) -> Result<StorageOpenInfo, StorageError> {
        let (key_count, log_bytes) = self.namespace_stats(namespace)?;
        Ok(StorageOpenInfo {
            key_count,
            log_bytes,
            recovered_torn_tail: false,
        })
    }

    fn get(&self, namespace: &str, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        let full_key = encode_storage_key(&self.key_prefix, namespace, key)?;
        match self.driver.get_item(&full_key)? {
            Some(raw) => Ok(Some(decode_storage_value(&raw)?)),
            None => Ok(None),
        }
    }

    fn put(&self, namespace: &str, key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        let full_key = encode_storage_key(&self.key_prefix, namespace, key)?;
        let encoded = encode_storage_value(value)?;
        self.driver.set_item(&full_key, &encoded)?;
        Ok(())
    }

    fn delete(&self, namespace: &str, key: &[u8]) -> Result<bool, StorageError> {
        let full_key = encode_storage_key(&self.key_prefix, namespace, key)?;
        let existed = self.driver.get_item(&full_key)?.is_some();
        if existed {
            self.driver.remove_item(&full_key)?;
        }
        Ok(existed)
    }

    fn scan_prefix(
        &self,
        namespace: &str,
        prefix: &[u8],
        limit: u32,
    ) -> Result<Vec<StorageEntry>, StorageError> {
        let scan_prefix = encode_scan_prefix(&self.key_prefix, namespace, prefix)?;
        self.driver.is_available()?;
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 {
            return Ok(Vec::new());
        }
        let mut keys = self.driver.keys_with_prefix(&scan_prefix)?;
        // Lowercase hex preserves raw byte lexicographical order identically.
        keys.sort();
        let mut out = Vec::with_capacity(keys.len().min(cap));
        for full_key in keys {
            let Some(raw_key) = decode_storage_key(&self.key_prefix, namespace, &full_key) else {
                continue;
            };
            let Some(raw_val) = self.driver.get_item(&full_key)? else {
                continue;
            };
            let value = decode_storage_value(&raw_val)?;
            out.push(StorageEntry {
                key: raw_key,
                value,
            });
            if out.len() >= cap {
                break;
            }
        }
        Ok(out)
    }

    fn scan_range(
        &self,
        namespace: &str,
        start: Option<&[u8]>,
        end: Option<&[u8]>,
        limit: u32,
    ) -> Result<Vec<StorageEntry>, StorageError> {
        let ns_prefix = encode_namespace_prefix(&self.key_prefix, namespace)?;
        let lo_hex = start
            .map(|s| encode_scan_prefix(&self.key_prefix, namespace, s))
            .transpose()?;
        let hi_hex = end
            .map(|e| encode_scan_prefix(&self.key_prefix, namespace, e))
            .transpose()?;
        self.driver.is_available()?;
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 || matches!((start, end), (Some(s), Some(e)) if s >= e) {
            return Ok(Vec::new());
        }
        let mut keys: Vec<String> = self
            .driver
            .keys_with_prefix(&ns_prefix)?
            .into_iter()
            .filter(|k| {
                lo_hex.as_ref().is_none_or(|lo| k.as_str() >= lo.as_str())
                    && hi_hex.as_ref().is_none_or(|hi| k.as_str() < hi.as_str())
            })
            .collect();
        keys.sort();
        let mut out = Vec::with_capacity(keys.len().min(cap));
        for full_key in keys {
            let Some(raw_key) = decode_storage_key(&self.key_prefix, namespace, &full_key) else {
                continue;
            };
            let Some(raw_val) = self.driver.get_item(&full_key)? else {
                continue;
            };
            let value = decode_storage_value(&raw_val)?;
            out.push(StorageEntry { key: raw_key, value });
            if out.len() >= cap {
                break;
            }
        }
        Ok(out)
    }

    fn count_prefix(&self, namespace: &str, prefix: &[u8]) -> Result<u64, StorageError> {
        let scan_prefix = encode_scan_prefix(&self.key_prefix, namespace, prefix)?;
        self.driver.is_available()?;
        let keys = self.driver.keys_with_prefix(&scan_prefix)?;
        let count = keys
            .iter()
            .filter(|k| decode_storage_key(&self.key_prefix, namespace, k).is_some())
            .count() as u64;
        Ok(count)
    }

    fn commit_batch(&self, namespace: &str, ops: &[StorageWriteOp]) -> Result<(), StorageError> {
        validate_namespace(namespace)?;
        validate_batch(ops)?;
        self.driver.is_available()?;
        if ops.is_empty() {
            return Ok(());
        }

        // Coalesce operations last-write-wins per unique encoded key before touching storage so
        // invalid inputs never partially mutate and redundant overwrites never inflate quota.
        let mut coalesced: BTreeMap<String, Option<String>> = BTreeMap::new();
        for op in ops {
            match op {
                StorageWriteOp::Put { key, value } => {
                    let full_key = encode_storage_key(&self.key_prefix, namespace, key)?;
                    let val = encode_storage_value(value)?;
                    coalesced.insert(full_key, Some(val));
                }
                StorageWriteOp::Delete { key } => {
                    let full_key = encode_storage_key(&self.key_prefix, namespace, key)?;
                    coalesced.insert(full_key, None);
                }
            }
        }

        let mut snapshots: HashMap<String, Option<String>> = HashMap::with_capacity(coalesced.len());
        let mut deletes: Vec<String> = Vec::new();
        let mut puts: Vec<(String, String)> = Vec::new();
        for (full_key, target) in coalesced {
            let prev = self.driver.get_item(&full_key)?;
            match target {
                None => {
                    if prev.is_some() {
                        snapshots.insert(full_key.clone(), prev);
                        deletes.push(full_key);
                    }
                }
                Some(val) => {
                    snapshots.insert(full_key.clone(), prev);
                    puts.push((full_key, val));
                }
            }
        }

        // Apply Deletes BEFORE Puts so key rotations/replacements free quota before allocating.
        let mut applied_keys: Vec<String> = Vec::with_capacity(deletes.len() + puts.len());
        let rollback = |applied: Vec<String>, snaps: &HashMap<String, Option<String>>| {
            // Free newly inserted keys first so restoring previous values cannot hit quota.
            let mut to_restore: Vec<(&str, &str)> = Vec::new();
            for k in &applied {
                if let Some(prev) = snaps.get(k) {
                    match prev {
                        None => {
                            let _ = self.driver.remove_item(k);
                        }
                        Some(old_val) => to_restore.push((k.as_str(), old_val.as_str())),
                    }
                }
            }
            for (k, old_val) in to_restore {
                let _ = self.driver.set_item(k, old_val);
            }
        };

        for k in deletes {
            if let Err(err) = self.driver.remove_item(&k) {
                rollback(applied_keys, &snapshots);
                return Err(err.into());
            }
            applied_keys.push(k);
        }
        for (k, v) in puts {
            if let Err(err) = self.driver.set_item(&k, &v) {
                rollback(applied_keys, &snapshots);
                return Err(err.into());
            }
            applied_keys.push(k);
        }
        Ok(())
    }

    fn compact(&self, namespace: &str) -> Result<CompactStats, StorageError> {
        let (live_keys, bytes) = self.namespace_stats(namespace)?;
        Ok(CompactStats {
            live_keys,
            bytes_before: bytes,
            bytes_after: bytes,
        })
    }
}
