//! Portable fenced-lease [`StorageOutboxLock`] implementing [`nativeview_query::OutboxLock`]
//! over any key-value string [`StorageBackend`], plus zero-`web-sys` browser
//! `WebStorageOutboxLock` backed by `localStorage` on `wasm32`.

use nativeview_query::{OutboxError, OutboxLock, OutboxLockLease, QueryPersister};

/// Default storage key prefix separating outbox lease metadata from persisted outbox payloads.
pub const DEFAULT_OUTBOX_LOCK_PREFIX: &str = "nv_outbox_lock:";

/// Minimal key-value string storage abstraction backing [`StorageOutboxLock`] (implemented by
/// browser `localStorage` on `wasm32` and deterministic in-memory backends in tests).
pub trait StorageBackend {
    /// Reads the UTF-8 string stored at `key`, or `None` if absent.
    fn get_item(&self, key: &str) -> Result<Option<String>, String>;
    /// Stores `value` at `key`.
    fn set_item(&self, key: &str, value: &str) -> Result<(), String>;
    /// Deletes `key` if present.
    fn remove_item(&self, key: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LeaseRecord {
    held: bool,
    fencing_token: u64,
    expires_at_ms: u64,
    last_written_token: u64,
    owner_id: String,
}

impl LeaseRecord {
    fn encode(&self) -> String {
        let held = u8::from(self.held);
        format!(
            "v1:{held}:{}:{}:{}:{}",
            self.fencing_token, self.expires_at_ms, self.last_written_token, self.owner_id
        )
    }

    fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(6, ':');
        if parts.next()? != "v1" {
            return None;
        }
        let held = match parts.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let fencing_token = parts.next()?.parse::<u64>().ok()?;
        let expires_at_ms = parts.next()?.parse::<u64>().ok()?;
        let last_written_token = parts.next()?.parse::<u64>().ok()?;
        let owner_id = parts.next()?.to_owned();
        Some(Self {
            held,
            fencing_token,
            expires_at_ms,
            last_written_token,
            owner_id,
        })
    }

    #[inline]
    fn matches_active_lease(&self, lease: &OutboxLockLease, now_ms: u64) -> bool {
        self.held
            && self.owner_id == lease.owner_id
            && self.fencing_token == lease.fencing_token
            && now_ms < self.expires_at_ms
    }
}

/// Fenced cross-tab [`OutboxLock`] storing monotonic lease tokens, TTL expiry, and last-written
/// fence watermarks inside any string key-value [`StorageBackend`].
#[derive(Debug, Clone)]
pub struct StorageOutboxLock<B> {
    backend: B,
    key_prefix: String,
}

impl<B> StorageOutboxLock<B> {
    /// Creates a [`StorageOutboxLock`] backed by `backend` using [`DEFAULT_OUTBOX_LOCK_PREFIX`].
    #[must_use]
    pub fn new(backend: B) -> Self {
        Self::with_key_prefix(backend, DEFAULT_OUTBOX_LOCK_PREFIX)
    }

    /// Creates a [`StorageOutboxLock`] backed by `backend` with a custom storage key prefix.
    #[must_use]
    pub fn with_key_prefix(backend: B, prefix: impl Into<String>) -> Self {
        Self {
            backend,
            key_prefix: prefix.into(),
        }
    }

    /// Returns a reference to the underlying [`StorageBackend`].
    #[inline]
    pub fn backend(&self) -> &B {
        &self.backend
    }

    fn storage_key_for(&self, lock_name: &str) -> String {
        let mut key = String::with_capacity(self.key_prefix.len() + lock_name.len());
        key.push_str(&self.key_prefix);
        key.push_str(lock_name);
        key
    }
}

impl<B: StorageBackend> StorageOutboxLock<B> {
    fn read_record(&self, lock_name: &str) -> Result<Option<LeaseRecord>, String> {
        let key = self.storage_key_for(lock_name);
        match self.backend.get_item(&key)? {
            Some(raw) => Ok(LeaseRecord::decode(&raw)),
            None => Ok(None),
        }
    }

    fn write_record(&self, lock_name: &str, rec: &LeaseRecord) -> Result<(), String> {
        let key = self.storage_key_for(lock_name);
        self.backend.set_item(&key, &rec.encode())
    }
}

impl<B: StorageBackend> OutboxLock for StorageOutboxLock<B> {
    fn try_acquire(
        &self,
        lock_name: &str,
        owner_id: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Option<OutboxLockLease> {
        let existing = self.read_record(lock_name).ok()?;
        let (next_token, last_written) = match existing {
            Some(cur) => {
                if cur.held && cur.owner_id != owner_id && now_ms < cur.expires_at_ms {
                    return None;
                }
                let base = cur.fencing_token.max(cur.last_written_token);
                (base.wrapping_add(1).max(1), cur.last_written_token)
            }
            None => (1, 0),
        };
        let expires_at_ms = now_ms.saturating_add(ttl_ms);
        let candidate = LeaseRecord {
            held: true,
            fencing_token: next_token,
            expires_at_ms,
            last_written_token: last_written,
            owner_id: owner_id.to_owned(),
        };
        self.write_record(lock_name, &candidate).ok()?;
        // Read-back verification detects concurrent cross-tab overwrite races.
        let confirmed = self.read_record(lock_name).ok()??;
        if !confirmed.held
            || confirmed.owner_id != owner_id
            || confirmed.fencing_token != next_token
        {
            return None;
        }
        Some(OutboxLockLease {
            lock_name: lock_name.to_owned(),
            owner_id: owner_id.to_owned(),
            fencing_token: next_token,
            expires_at_ms,
        })
    }

    fn renew(&self, lease: &OutboxLockLease, ttl_ms: u64, now_ms: u64) -> Option<OutboxLockLease> {
        let mut cur = self.read_record(&lease.lock_name).ok()??;
        if !cur.matches_active_lease(lease, now_ms) {
            return None;
        }
        let next_exp = now_ms.saturating_add(ttl_ms);
        cur.expires_at_ms = next_exp;
        self.write_record(&lease.lock_name, &cur).ok()?;
        let confirmed = self.read_record(&lease.lock_name).ok()??;
        if !confirmed.held
            || confirmed.owner_id != lease.owner_id
            || confirmed.fencing_token != lease.fencing_token
        {
            return None;
        }
        Some(OutboxLockLease {
            lock_name: lease.lock_name.clone(),
            owner_id: lease.owner_id.clone(),
            fencing_token: lease.fencing_token,
            expires_at_ms: next_exp,
        })
    }

    fn write_fenced<P: QueryPersister>(
        &self,
        persister: &P,
        storage_key: &str,
        lease: &OutboxLockLease,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<(), OutboxError> {
        if lease.lock_name != storage_key {
            return Err(OutboxError::LeaseLost);
        }
        let cur = self
            .read_record(storage_key)
            .map_err(|_| OutboxError::LeaseLost)?
            .ok_or(OutboxError::LeaseLost)?;
        if !cur.matches_active_lease(lease, now_ms) || lease.fencing_token < cur.last_written_token
        {
            return Err(OutboxError::LeaseLost);
        }
        persister
            .save(storage_key, bytes)
            .map_err(OutboxError::Persist)?;
        // Re-verify before advancing `last_written_token` so a concurrent takeover or renewal
        // isn't clobbered.
        let mut after = self
            .read_record(storage_key)
            .map_err(|_| OutboxError::LeaseLost)?
            .ok_or(OutboxError::LeaseLost)?;
        if !after.matches_active_lease(lease, now_ms)
            || lease.fencing_token < after.last_written_token
        {
            return Err(OutboxError::LeaseLost);
        }
        after.last_written_token = after.last_written_token.max(lease.fencing_token);
        self.write_record(storage_key, &after)
            .map_err(|e| OutboxError::Persist(nativeview_query::PersistError::Storage(e)))?;
        Ok(())
    }

    fn renew_and_write_fenced<P: QueryPersister>(
        &self,
        persister: &P,
        storage_key: &str,
        lease: &OutboxLockLease,
        ttl_ms: u64,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<OutboxLockLease, OutboxError> {
        if lease.lock_name != storage_key {
            return Err(OutboxError::LeaseLost);
        }
        let cur = self
            .read_record(storage_key)
            .map_err(|_| OutboxError::LeaseLost)?
            .ok_or(OutboxError::LeaseLost)?;
        if !cur.matches_active_lease(lease, now_ms) || lease.fencing_token < cur.last_written_token
        {
            return Err(OutboxError::LeaseLost);
        }
        persister
            .save(storage_key, bytes)
            .map_err(OutboxError::Persist)?;
        let mut after = self
            .read_record(storage_key)
            .map_err(|_| OutboxError::LeaseLost)?
            .ok_or(OutboxError::LeaseLost)?;
        if !after.matches_active_lease(lease, now_ms)
            || lease.fencing_token < after.last_written_token
        {
            return Err(OutboxError::LeaseLost);
        }
        let next_exp = after.expires_at_ms.max(now_ms.saturating_add(ttl_ms));
        after.expires_at_ms = next_exp;
        after.last_written_token = after.last_written_token.max(lease.fencing_token);
        self.write_record(storage_key, &after)
            .map_err(|e| OutboxError::Persist(nativeview_query::PersistError::Storage(e)))?;
        Ok(OutboxLockLease {
            lock_name: lease.lock_name.clone(),
            owner_id: lease.owner_id.clone(),
            fencing_token: lease.fencing_token,
            expires_at_ms: next_exp,
        })
    }

    fn release(&self, lease: &OutboxLockLease) -> bool {
        let Ok(Some(mut cur)) = self.read_record(&lease.lock_name) else {
            return false;
        };
        if !cur.held
            || cur.owner_id != lease.owner_id
            || cur.fencing_token != lease.fencing_token
        {
            return false;
        }
        cur.held = false;
        cur.expires_at_ms = 0;
        self.write_record(&lease.lock_name, &cur).is_ok()
    }

    fn holder(&self, lock_name: &str, now_ms: u64) -> Option<OutboxLockLease> {
        let cur = self.read_record(lock_name).ok()??;
        if cur.held && now_ms < cur.expires_at_ms {
            Some(OutboxLockLease {
                lock_name: lock_name.to_owned(),
                owner_id: cur.owner_id,
                fencing_token: cur.fencing_token,
                expires_at_ms: cur.expires_at_ms,
            })
        } else {
            None
        }
    }
}

/// Zero-`web-sys` browser `localStorage` backend used by [`WebStorageOutboxLock`].
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
#[derive(Clone)]
struct LocalStorageBackend {
    storage: wasm_bindgen::JsValue,
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
impl StorageBackend for LocalStorageBackend {
    fn get_item(&self, key: &str) -> Result<Option<String>, String> {
        crate::persist::storage_get_item(&self.storage, key)
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), String> {
        crate::persist::storage_set_item(&self.storage, key, value)
    }

    fn remove_item(&self, key: &str) -> Result<(), String> {
        crate::persist::storage_remove_item(&self.storage, key)
    }
}

/// Browser `localStorage`-backed [`OutboxLock`] for cross-tab outbox leader election and fenced
/// persistence without pulling in `web-sys`.
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
#[derive(Clone)]
pub struct WebStorageOutboxLock {
    inner: StorageOutboxLock<LocalStorageBackend>,
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
impl WebStorageOutboxLock {
    /// Connects to `globalThis.localStorage` using [`DEFAULT_OUTBOX_LOCK_PREFIX`].
    pub fn local_storage() -> Result<Self, nativeview_query::PersistError> {
        Self::with_key_prefix(DEFAULT_OUTBOX_LOCK_PREFIX)
    }

    /// Connects to `globalThis.localStorage` using an explicit lock-key prefix.
    pub fn with_key_prefix(
        prefix: impl Into<String>,
    ) -> Result<Self, nativeview_query::PersistError> {
        let storage = crate::persist::open_storage(false)?;
        Ok(Self {
            inner: StorageOutboxLock::with_key_prefix(LocalStorageBackend { storage }, prefix),
        })
    }
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
impl OutboxLock for WebStorageOutboxLock {
    #[inline]
    fn try_acquire(
        &self,
        lock_name: &str,
        owner_id: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Option<OutboxLockLease> {
        self.inner.try_acquire(lock_name, owner_id, ttl_ms, now_ms)
    }

    #[inline]
    fn renew(&self, lease: &OutboxLockLease, ttl_ms: u64, now_ms: u64) -> Option<OutboxLockLease> {
        self.inner.renew(lease, ttl_ms, now_ms)
    }

    #[inline]
    fn write_fenced<P: QueryPersister>(
        &self,
        persister: &P,
        storage_key: &str,
        lease: &OutboxLockLease,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<(), OutboxError> {
        self.inner
            .write_fenced(persister, storage_key, lease, now_ms, bytes)
    }

    #[inline]
    fn renew_and_write_fenced<P: QueryPersister>(
        &self,
        persister: &P,
        storage_key: &str,
        lease: &OutboxLockLease,
        ttl_ms: u64,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<OutboxLockLease, OutboxError> {
        self.inner
            .renew_and_write_fenced(persister, storage_key, lease, ttl_ms, now_ms, bytes)
    }

    #[inline]
    fn release(&self, lease: &OutboxLockLease) -> bool {
        self.inner.release(lease)
    }

    #[inline]
    fn holder(&self, lock_name: &str, now_ms: u64) -> Option<OutboxLockLease> {
        self.inner.holder(lock_name, now_ms)
    }
}
