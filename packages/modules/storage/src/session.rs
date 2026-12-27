//! Process-session-scoped key-value store ([`SessionStorage`]) mirroring browser `sessionStorage`
//! semantics on native targets while implementing [`StorageBackend`].

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::backend::StorageBackend;
use crate::{
    validate_batch, validate_key, validate_namespace, validate_value, CompactStats, StorageEntry,
    StorageError, StorageOpenInfo, StorageWriteOp, MAX_BATCH_OPS, MAX_KEY_LEN,
};

struct SessionState {
    namespaces: BTreeMap<String, BTreeMap<Vec<u8>, Vec<u8>>>,
    max_bytes: Option<usize>,
    unavailable: Option<String>,
}

impl SessionState {
    fn new(max_bytes: Option<usize>) -> Self {
        Self {
            namespaces: BTreeMap::new(),
            max_bytes,
            unavailable: None,
        }
    }

    fn total_bytes(&self) -> usize {
        self.namespaces
            .values()
            .flat_map(|m| m.iter())
            .map(|(k, v)| k.len() + v.len())
            .sum()
    }

    fn check_available(&self) -> Result<(), StorageError> {
        if let Some(reason) = &self.unavailable {
            return Err(StorageError::Unavailable(reason.clone()));
        }
        Ok(())
    }
}

/// Process-session-scoped in-memory key-value store implementing [`StorageBackend`].
///
/// Use [`SessionStorage::global`] for process-lifetime shared session state across screens and
/// windows (matching browser tab `window.sessionStorage`), or [`SessionStorage::isolated`] for
/// deterministic parallel unit tests.
pub struct SessionStorage {
    state: Mutex<SessionState>,
}

impl Default for SessionStorage {
    fn default() -> Self {
        Self::isolated()
    }
}

impl SessionStorage {
    /// Returns the process-wide shared session store (lives until process exit).
    #[must_use]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<SessionStorage> = OnceLock::new();
        GLOBAL.get_or_init(Self::isolated)
    }

    /// Creates a fresh isolated [`SessionStorage`] instance.
    #[must_use]
    pub fn isolated() -> Self {
        Self {
            state: Mutex::new(SessionState::new(None)),
        }
    }

    /// Creates an isolated [`SessionStorage`] enforcing a strict total byte cap across all keys
    /// and values.
    #[must_use]
    pub fn with_quota_bytes(max_bytes: usize) -> Self {
        Self {
            state: Mutex::new(SessionState::new(Some(max_bytes))),
        }
    }

    /// Updates the byte quota cap (`None` disables the cap).
    pub fn set_quota_bytes(&self, max_bytes: Option<usize>) {
        self.lock().max_bytes = max_bytes;
    }

    /// Simulates unavailable session storage (e.g. `SecurityError`) when `Some`.
    pub fn set_unavailable(&self, reason: Option<String>) {
        self.lock().unavailable = reason;
    }

    /// Reads a UTF-8 string value from `(namespace, key)`.
    pub fn get_str(&self, namespace: &str, key: &str) -> Result<Option<String>, StorageError> {
        match self.get(namespace, key.as_bytes())? {
            Some(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|err| StorageError::Corrupt(format!("invalid UTF-8 session value: {err}"))),
            None => Ok(None),
        }
    }

    /// Writes a UTF-8 string value into `(namespace, key)`.
    pub fn put_str(&self, namespace: &str, key: &str, value: &str) -> Result<(), StorageError> {
        self.put(namespace, key.as_bytes(), value.as_bytes())
    }

    /// Removes a UTF-8 string key from `namespace`, returning `true` if it existed.
    pub fn remove_str(&self, namespace: &str, key: &str) -> Result<bool, StorageError> {
        self.delete(namespace, key.as_bytes())
    }

    /// Removes all entries in `namespace`.
    pub fn clear_namespace(&self, namespace: &str) -> Result<(), StorageError> {
        validate_namespace(namespace)?;
        let mut guard = self.lock();
        guard.check_available()?;
        guard.namespaces.remove(namespace);
        Ok(())
    }

    /// Removes all entries across every namespace in this session store.
    pub fn clear_all(&self) -> Result<(), StorageError> {
        let mut guard = self.lock();
        guard.check_available()?;
        guard.namespaces.clear();
        Ok(())
    }

    /// Returns the number of live entries in `namespace`.
    pub fn len_namespace(&self, namespace: &str) -> Result<usize, StorageError> {
        validate_namespace(namespace)?;
        let guard = self.lock();
        guard.check_available()?;
        Ok(guard.namespaces.get(namespace).map_or(0, BTreeMap::len))
    }

    /// Returns all keys currently stored in `namespace` in lexicographical order.
    pub fn keys_namespace(&self, namespace: &str) -> Result<Vec<Vec<u8>>, StorageError> {
        validate_namespace(namespace)?;
        let guard = self.lock();
        guard.check_available()?;
        Ok(guard
            .namespaces
            .get(namespace)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default())
    }

    fn lock(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl StorageBackend for SessionStorage {
    fn open(&self, namespace: &str) -> Result<StorageOpenInfo, StorageError> {
        validate_namespace(namespace)?;
        let guard = self.lock();
        guard.check_available()?;
        let (key_count, log_bytes) = guard.namespaces.get(namespace).map_or((0, 0), |m| {
            let bytes = m.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum();
            (m.len() as u64, bytes)
        });
        Ok(StorageOpenInfo {
            key_count,
            log_bytes,
            recovered_torn_tail: false,
        })
    }

    fn get(&self, namespace: &str, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        validate_namespace(namespace)?;
        validate_key(key)?;
        let guard = self.lock();
        guard.check_available()?;
        Ok(guard.namespaces.get(namespace).and_then(|m| m.get(key).cloned()))
    }

    fn put(&self, namespace: &str, key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        validate_namespace(namespace)?;
        validate_key(key)?;
        validate_value(value)?;
        let mut guard = self.lock();
        guard.check_available()?;
        if let Some(cap) = guard.max_bytes {
            let old_len = guard
                .namespaces
                .get(namespace)
                .and_then(|m| m.get(key))
                .map_or(0, |v| key.len() + v.len());
            let new_len = key.len() + value.len();
            let projected = guard
                .total_bytes()
                .saturating_sub(old_len)
                .saturating_add(new_len);
            if projected > cap {
                return Err(StorageError::QuotaExceeded(format!(
                    "sessionStorage quota exceeded ({projected} > {cap} bytes)"
                )));
            }
        }
        guard
            .namespaces
            .entry(namespace.to_owned())
            .or_default()
            .insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    fn delete(&self, namespace: &str, key: &[u8]) -> Result<bool, StorageError> {
        validate_namespace(namespace)?;
        validate_key(key)?;
        let mut guard = self.lock();
        guard.check_available()?;
        Ok(guard
            .namespaces
            .get_mut(namespace)
            .and_then(|m| m.remove(key))
            .is_some())
    }

    fn scan_prefix(
        &self,
        namespace: &str,
        prefix: &[u8],
        limit: u32,
    ) -> Result<Vec<StorageEntry>, StorageError> {
        validate_namespace(namespace)?;
        if prefix.len() > MAX_KEY_LEN {
            return Err(StorageError::InvalidArg(
                "storage prefix exceeds MAX_KEY_LEN".into(),
            ));
        }
        let guard = self.lock();
        guard.check_available()?;
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 {
            return Ok(Vec::new());
        }
        let Some(map) = guard.namespaces.get(namespace) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for (k, v) in map.range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded)) {
            if !k.starts_with(prefix) {
                break;
            }
            out.push(StorageEntry {
                key: k.clone(),
                value: v.clone(),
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
        validate_namespace(namespace)?;
        if start.is_some_and(|s| s.len() > MAX_KEY_LEN)
            || end.is_some_and(|e| e.len() > MAX_KEY_LEN)
        {
            return Err(StorageError::InvalidArg(
                "storage range bound exceeds MAX_KEY_LEN".into(),
            ));
        }
        let guard = self.lock();
        guard.check_available()?;
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 || matches!((start, end), (Some(s), Some(e)) if s >= e) {
            return Ok(Vec::new());
        }
        let Some(map) = guard.namespaces.get(namespace) else {
            return Ok(Vec::new());
        };
        let lo = start.map_or(Bound::Unbounded, Bound::Included);
        let hi = end.map_or(Bound::Unbounded, Bound::Excluded);
        let mut out = Vec::new();
        for (k, v) in map.range::<[u8], _>((lo, hi)) {
            out.push(StorageEntry {
                key: k.clone(),
                value: v.clone(),
            });
            if out.len() >= cap {
                break;
            }
        }
        Ok(out)
    }

    fn count_prefix(&self, namespace: &str, prefix: &[u8]) -> Result<u64, StorageError> {
        validate_namespace(namespace)?;
        if prefix.len() > MAX_KEY_LEN {
            return Err(StorageError::InvalidArg(
                "storage prefix exceeds MAX_KEY_LEN".into(),
            ));
        }
        let guard = self.lock();
        guard.check_available()?;
        let Some(map) = guard.namespaces.get(namespace) else {
            return Ok(0);
        };
        let mut count = 0u64;
        for (k, _) in map.range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded)) {
            if !k.starts_with(prefix) {
                break;
            }
            count = count.saturating_add(1);
        }
        Ok(count)
    }

    fn commit_batch(&self, namespace: &str, ops: &[StorageWriteOp]) -> Result<(), StorageError> {
        validate_namespace(namespace)?;
        validate_batch(ops)?;
        let mut guard = self.lock();
        guard.check_available()?;
        if ops.is_empty() {
            return Ok(());
        }
        // Coalesce last-write-wins so duplicate overwrites never inflate quota checks.
        let mut coalesced: BTreeMap<&[u8], Option<&[u8]>> = BTreeMap::new();
        for op in ops {
            match op {
                StorageWriteOp::Put { key, value } => {
                    coalesced.insert(key.as_slice(), Some(value.as_slice()));
                }
                StorageWriteOp::Delete { key } => {
                    coalesced.insert(key.as_slice(), None);
                }
            }
        }
        if let Some(cap) = guard.max_bytes {
            let mut projected = guard.total_bytes();
            for (&k, target) in &coalesced {
                let old_len = guard
                    .namespaces
                    .get(namespace)
                    .and_then(|m| m.get(k))
                    .map_or(0, |v| k.len() + v.len());
                projected = projected.saturating_sub(old_len);
                if let Some(v) = target {
                    projected = projected.saturating_add(k.len() + v.len());
                }
            }
            if projected > cap {
                return Err(StorageError::QuotaExceeded(format!(
                    "sessionStorage batch quota exceeded ({projected} > {cap} bytes)"
                )));
            }
        }
        let map = guard.namespaces.entry(namespace.to_owned()).or_default();
        for (k, target) in coalesced {
            match target {
                Some(v) => {
                    map.insert(k.to_vec(), v.to_vec());
                }
                None => {
                    map.remove(k);
                }
            }
        }
        Ok(())
    }

    fn compact(&self, namespace: &str) -> Result<CompactStats, StorageError> {
        let info = self.open(namespace)?;
        Ok(CompactStats {
            live_keys: info.key_count,
            bytes_before: info.log_bytes,
            bytes_after: info.log_bytes,
        })
    }
}
