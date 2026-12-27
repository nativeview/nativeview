//! Cross-tab outbox leader-lock seam ([`OutboxLock`]) and deterministic [`MemoryOutboxLock`]
//! supporting atomic fenced persistence and stale-lease takeover on tab reload/crash without
//! coupling `nativeview-query` to browser APIs (`navigator.locks` adapters bind directly to
//! [`OutboxLock`]).

use std::collections::BTreeMap;

use crate::engine::CacheLock;
use crate::persist::QueryPersister;
use crate::types::Shared;

use super::types::OutboxError;

/// Active exclusive lease granting one tab/process ownership over draining a persisted
/// [`super::MutationQueue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxLockLease {
    /// Logical lock name (typically scoped to tenant/outbox key).
    pub lock_name: String,
    /// Unique identifier of the tab or worker holding this lease.
    pub owner_id: String,
    /// Monotonic fencing token incremented on every acquisition / takeover.
    pub fencing_token: u64,
    /// Expiration timestamp in milliseconds (relative to caller's clock).
    pub expires_at_ms: u64,
}

impl OutboxLockLease {
    /// Returns `true` when this lease has not expired at `now_ms`.
    #[inline]
    pub const fn is_valid_at(&self, now_ms: u64) -> bool {
        now_ms < self.expires_at_ms
    }
}

/// Pluggable exclusive-owner lock seam for cross-tab outbox reload adoption (`navigator.locks`,
/// `localStorage` lease, or native file lock).
pub trait OutboxLock {
    /// Attempts to acquire `lock_name` for `owner_id` with lease duration `ttl_ms` at `now_ms`.
    fn try_acquire(
        &self,
        lock_name: &str,
        owner_id: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Option<OutboxLockLease>;

    /// Extends an existing unexpired lease held by `lease.owner_id` with matching `fencing_token`.
    ///
    /// Returns `None` if the lease has already expired (`now_ms >= cur.expires_at_ms`) or been
    /// superseded by another tab's takeover.
    fn renew(&self, lease: &OutboxLockLease, ttl_ms: u64, now_ms: u64) -> Option<OutboxLockLease>;

    /// Verifies that `lease` is still the active, unexpired fencing owner at `now_ms`.
    fn verify(&self, lease: &OutboxLockLease, now_ms: u64) -> bool {
        self.holder(&lease.lock_name, now_ms).is_some_and(|cur| {
            cur.owner_id == lease.owner_id && cur.fencing_token == lease.fencing_token
        })
    }

    /// Atomically verifies `lease` is bound to `storage_key` and still the active unexpired
    /// fencing owner, then writes `bytes` to `persister`.
    ///
    /// Implementers MUST execute lease verification and persistence inside one atomic lock or
    /// compare-and-swap transaction so no concurrent takeover can interleave between check and
    /// write.
    fn write_fenced<P: QueryPersister>(
        &self,
        persister: &P,
        storage_key: &str,
        lease: &OutboxLockLease,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<(), OutboxError>;

    /// Atomically renews `lease` by `ttl_ms` and writes `bytes` to `persister` inside one fenced
    /// critical section or transaction, returning the renewed lease only when persistence succeeds.
    #[allow(clippy::too_many_arguments)]
    fn renew_and_write_fenced<P: QueryPersister>(
        &self,
        persister: &P,
        storage_key: &str,
        lease: &OutboxLockLease,
        ttl_ms: u64,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<OutboxLockLease, OutboxError>;

    /// Releases `lease` if it is still the active fencing token.
    fn release(&self, lease: &OutboxLockLease) -> bool;

    /// Returns the current unexpired holder of `lock_name` at `now_ms`, if any.
    fn holder(&self, lock_name: &str, now_ms: u64) -> Option<OutboxLockLease>;
}

#[derive(Default)]
struct LockTable {
    next_token: u64,
    leases: BTreeMap<String, OutboxLockLease>,
    last_written_token: BTreeMap<String, u64>,
}

/// Deterministic shared in-memory [`OutboxLock`] (`Clone`) for headless multi-tab tests and
/// single-process runtimes. Executes lease verification, monotonic token checking, and persistence
/// inside one atomic `CacheLock` critical section.
#[derive(Clone)]
pub struct MemoryOutboxLock {
    inner: Shared<CacheLock<LockTable>>,
}

impl Default for MemoryOutboxLock {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryOutboxLock {
    /// Creates a new empty in-memory outbox lock table.
    pub fn new() -> Self {
        Self {
            inner: Shared::new(CacheLock::new(LockTable::default())),
        }
    }
}

impl OutboxLock for MemoryOutboxLock {
    fn try_acquire(
        &self,
        lock_name: &str,
        owner_id: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Option<OutboxLockLease> {
        self.inner.with(|tbl| {
            if let Some(existing) = tbl.leases.get(lock_name)
                && existing.owner_id != owner_id
                && now_ms < existing.expires_at_ms
            {
                return None;
            }
            tbl.next_token = tbl.next_token.wrapping_add(1).max(1);
            let lease = OutboxLockLease {
                lock_name: lock_name.to_owned(),
                owner_id: owner_id.to_owned(),
                fencing_token: tbl.next_token,
                expires_at_ms: now_ms.saturating_add(ttl_ms),
            };
            tbl.leases.insert(lock_name.to_owned(), lease.clone());
            Some(lease)
        })
    }

    fn renew(&self, lease: &OutboxLockLease, ttl_ms: u64, now_ms: u64) -> Option<OutboxLockLease> {
        self.inner.with(|tbl| {
            let cur = tbl.leases.get_mut(&lease.lock_name)?;
            if cur.owner_id != lease.owner_id
                || cur.fencing_token != lease.fencing_token
                || now_ms >= cur.expires_at_ms
            {
                return None;
            }
            cur.expires_at_ms = now_ms.saturating_add(ttl_ms);
            Some(cur.clone())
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
        self.inner.with(|tbl| {
            let Some(cur) = tbl.leases.get(storage_key) else {
                return Err(OutboxError::LeaseLost);
            };
            if cur.owner_id != lease.owner_id
                || cur.fencing_token != lease.fencing_token
                || now_ms >= cur.expires_at_ms
            {
                return Err(OutboxError::LeaseLost);
            }
            if tbl
                .last_written_token
                .get(storage_key)
                .is_some_and(|&prev| lease.fencing_token < prev)
            {
                return Err(OutboxError::LeaseLost);
            }
            persister
                .save(storage_key, bytes)
                .map_err(OutboxError::Persist)?;
            tbl.last_written_token
                .insert(storage_key.to_owned(), lease.fencing_token);
            Ok(())
        })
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
        self.inner.with(|tbl| {
            let Some(cur) = tbl.leases.get(storage_key).cloned() else {
                return Err(OutboxError::LeaseLost);
            };
            if cur.owner_id != lease.owner_id
                || cur.fencing_token != lease.fencing_token
                || now_ms >= cur.expires_at_ms
            {
                return Err(OutboxError::LeaseLost);
            }
            if tbl
                .last_written_token
                .get(storage_key)
                .is_some_and(|&prev| lease.fencing_token < prev)
            {
                return Err(OutboxError::LeaseLost);
            }
            persister
                .save(storage_key, bytes)
                .map_err(OutboxError::Persist)?;
            tbl.last_written_token
                .insert(storage_key.to_owned(), lease.fencing_token);
            let mut renewed = cur;
            renewed.expires_at_ms = now_ms.saturating_add(ttl_ms);
            tbl.leases.insert(storage_key.to_owned(), renewed.clone());
            Ok(renewed)
        })
    }

    fn release(&self, lease: &OutboxLockLease) -> bool {
        self.inner.with(|tbl| {
            let matches = tbl.leases.get(&lease.lock_name).is_some_and(|cur| {
                cur.owner_id == lease.owner_id && cur.fencing_token == lease.fencing_token
            });
            if matches {
                tbl.leases.remove(&lease.lock_name);
                true
            } else {
                false
            }
        })
    }

    fn holder(&self, lock_name: &str, now_ms: u64) -> Option<OutboxLockLease> {
        self.inner.with(|tbl| {
            tbl.leases
                .get(lock_name)
                .filter(|cur| now_ms < cur.expires_at_ms)
                .cloned()
        })
    }
}
