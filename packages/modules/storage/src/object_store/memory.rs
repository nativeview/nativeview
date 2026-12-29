//! Deterministic in-memory [`AsyncObjectStore`] with byte-quota enforcement and fault injection.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{Mutex, MutexGuard};

use crate::{
    validate_batch, validate_key, validate_namespace, validate_value, StorageEntry, StorageError,
    StorageWriteOp, MAX_BATCH_OPS, MAX_KEY_LEN,
};

use super::{
    prefix_upper_bound, validate_multi_batch, validate_range_bounds, AsyncObjectStore,
    StorageFuture, StoreWriteOp,
};

struct MemoryObjectStoreState {
    stores: BTreeMap<String, BTreeMap<Vec<u8>, Vec<u8>>>,
    max_bytes: Option<usize>,
    unavailable: Option<String>,
}

impl MemoryObjectStoreState {
    fn total_bytes(&self) -> usize {
        self.stores.values().flat_map(|m| m.iter()).map(|(k, v)| k.len() + v.len()).sum()
    }
    fn check_available(&self) -> Result<(), StorageError> {
        crate::check_storage_available(&self.unavailable)
    }
}

/// Deterministic thread-safe in-memory [`AsyncObjectStore`] with optional byte-quota enforcement
/// and availability fault injection for tests and non-`wasm32` hosts.
pub struct MemoryObjectStore {
    db_name: String,
    state: Mutex<MemoryObjectStoreState>,
}

impl MemoryObjectStore {
    pub fn new(db_name: impl Into<String>) -> Result<Self, StorageError> {
        let db_name = db_name.into();
        validate_namespace(&db_name)?;
        Ok(Self {
            db_name,
            state: Mutex::new(MemoryObjectStoreState {
                stores: BTreeMap::new(),
                max_bytes: None,
                unavailable: None,
            }),
        })
    }

    pub fn with_quota_bytes(db_name: impl Into<String>, max_bytes: usize) -> Result<Self, StorageError> {
        let store = Self::new(db_name)?;
        store.set_quota_bytes(Some(max_bytes));
        Ok(store)
    }

    pub fn set_quota_bytes(&self, max_bytes: Option<usize>) { self.lock().max_bytes = max_bytes; }
    pub fn set_unavailable(&self, reason: Option<String>) { self.lock().unavailable = reason; }
    fn lock(&self) -> MutexGuard<'_, MemoryObjectStoreState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn scan_range_sync(
        &self,
        store: &str,
        start: Option<&[u8]>,
        end: Option<&[u8]>,
        limit: u32,
    ) -> Result<Vec<StorageEntry>, StorageError> {
        let non_empty = validate_range_bounds(start, end)?;
        let guard = self.lock();
        guard.check_available()?;
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if !non_empty || cap == 0 { return Ok(Vec::new()); }
        let Some(map) = guard.stores.get(store) else { return Ok(Vec::new()) };
        let lo = start.map_or(Bound::Unbounded, Bound::Included);
        let hi = end.map_or(Bound::Unbounded, Bound::Excluded);
        let mut out = Vec::new();
        for (k, v) in map.range::<[u8], _>((lo, hi)) {
            out.push(StorageEntry { key: k.clone(), value: v.clone() });
            if out.len() >= cap { break; }
        }
        Ok(out)
    }

    fn commit_multi_sync(&self, ops: &[StoreWriteOp]) -> Result<(), StorageError> {
        let mut guard = self.lock();
        guard.check_available()?;
        if ops.is_empty() { return Ok(()); }
        let mut coalesced: BTreeMap<(&str, &[u8]), Option<&[u8]>> = BTreeMap::new();
        for op in ops {
            match op {
                StoreWriteOp::Put { store, key, value } => {
                    coalesced.insert((store.as_str(), key.as_slice()), Some(value.as_slice()));
                }
                StoreWriteOp::Delete { store, key } => {
                    coalesced.insert((store.as_str(), key.as_slice()), None);
                }
            }
        }
        if let Some(cap) = guard.max_bytes {
            let mut projected = guard.total_bytes();
            for (&(store, key), target) in &coalesced {
                let old_bytes = guard
                    .stores
                    .get(store)
                    .and_then(|m| m.get(key))
                    .map_or(0, |v| key.len() + v.len());
                projected = projected.saturating_sub(old_bytes);
                if let Some(val) = target {
                    projected = projected.saturating_add(key.len() + val.len());
                }
            }
            if projected > cap {
                return Err(StorageError::QuotaExceeded(format!(
                    "object store transaction quota exceeded ({projected} > {cap} bytes)"
                )));
            }
        }
        for ((store, key), target) in coalesced {
            match target {
                Some(val) => {
                    guard.stores.entry(store.to_owned()).or_default().insert(key.to_vec(), val.to_vec());
                }
                None => {
                    if let Some(map) = guard.stores.get_mut(store) {
                        map.remove(key);
                    }
                }
            }
        }
        Ok(())
    }
}

impl AsyncObjectStore for MemoryObjectStore {
    fn db_name(&self) -> &str { &self.db_name }

    fn get<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<Option<Vec<u8>>, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_key(key)?;
            let guard = self.lock();
            guard.check_available()?;
            Ok(guard.stores.get(store).and_then(|m| m.get(key).cloned()))
        })())
    }

    fn put<'a>(&'a self, store: &'a str, key: &'a [u8], value: &'a [u8]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_key(key)?;
            validate_value(value)?;
            let mut guard = self.lock();
            guard.check_available()?;
            if let Some(cap) = guard.max_bytes {
                let old_bytes = guard.stores.get(store).and_then(|m| m.get(key)).map_or(0, |v| key.len() + v.len());
                let projected = guard.total_bytes().saturating_sub(old_bytes).saturating_add(key.len() + value.len());
                if projected > cap {
                    return Err(StorageError::QuotaExceeded(format!(
                        "object store quota exceeded ({projected} > {cap} bytes)"
                    )));
                }
            }
            guard.stores.entry(store.to_owned()).or_default().insert(key.to_vec(), value.to_vec());
            Ok(())
        })())
    }

    fn delete<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<bool, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_key(key)?;
            let mut guard = self.lock();
            guard.check_available()?;
            Ok(guard.stores.get_mut(store).and_then(|m| m.remove(key)).is_some())
        })())
    }

    fn clear<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            let mut guard = self.lock();
            guard.check_available()?;
            if let Some(map) = guard.stores.get_mut(store) { map.clear(); }
            Ok(())
        })())
    }

    fn count<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<u64, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            let guard = self.lock();
            guard.check_available()?;
            Ok(guard.stores.get(store).map_or(0, |m| m.len() as u64))
        })())
    }

    fn scan_prefix<'a>(&'a self, store: &'a str, prefix: &'a [u8], limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        let upper = prefix_upper_bound(prefix);
        let start = (!prefix.is_empty()).then_some(prefix);
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            if prefix.len() > MAX_KEY_LEN {
                return Err(StorageError::InvalidArg("storage prefix exceeds MAX_KEY_LEN".into()));
            }
            self.scan_range_sync(store, start, upper.as_deref(), limit)
        })())
    }

    fn get_range<'a>(&'a self, store: &'a str, start: Option<&'a [u8]>, end: Option<&'a [u8]>, limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            self.scan_range_sync(store, start, end, limit)
        })())
    }

    fn commit_batch<'a>(&'a self, store: &'a str, ops: &'a [StorageWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_namespace(store)?;
            validate_batch(ops)?;
            let multi: Vec<StoreWriteOp> = ops
                .iter()
                .map(|op| match op {
                    StorageWriteOp::Put { key, value } => StoreWriteOp::Put {
                        store: store.to_owned(),
                        key: key.clone(),
                        value: value.clone(),
                    },
                    StorageWriteOp::Delete { key } => StoreWriteOp::Delete {
                        store: store.to_owned(),
                        key: key.clone(),
                    },
                })
                .collect();
            self.commit_multi_sync(&multi)
        })())
    }

    fn commit_multi_batch<'a>(&'a self, ops: &'a [StoreWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        StorageFuture::ready((|| {
            validate_multi_batch(ops)?;
            self.commit_multi_sync(ops)
        })())
    }
}
