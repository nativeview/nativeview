//! Offline query cache persistence built on `NV0Q` v2 snapshots wrapped in versioned `NVQP` v1
//! binary envelopes.
//!
//! By default, only settled `Ok` entries are persisted so transient protocol/network errors or
//! `StreamPending` markers from an earlier session never poison cold boot. Callers who explicitly
//! want settled `DomainErr` entries persisted may opt in via
//! [`PersistConfig::include_domain_errors`].

mod envelope;
#[cfg(not(target_arch = "wasm32"))]
mod file;

use std::collections::BTreeMap;

use nativeview_rpc::{MaybeSend, MaybeSync, Transport};

pub use self::envelope::{
    buster_hash, decode_persist_envelope, encode_persist_envelope, PersistEnvelopeRef,
    PersistError, MAX_PERSIST_ENVELOPE_BYTES, MAX_PERSIST_PAYLOAD_BYTES, NVQP_HEADER_BYTES,
    NVQP_MAGIC, NVQP_VERSION,
};
#[cfg(not(target_arch = "wasm32"))]
pub use self::file::FilePersister;

use crate::engine::{CacheLock, QueryClient};
use crate::hydrate::HydrateMode;
use crate::types::Shared;

/// Default maximum offline snapshot age: 24 hours (`86_400_000` ms).
pub const DEFAULT_PERSIST_MAX_AGE_MS: u64 = 24 * 60 * 60 * 1_000;

/// Configuration for [`QueryClient::persist_to`] and [`QueryClient::restore_from`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistConfig {
    /// Storage key passed to [`QueryPersister`].
    pub key: String,
    /// Cache-busting version/schema string hashed with `xxh64`. Changing this rejects older
    /// persisted snapshots with [`PersistError::BusterMismatch`].
    pub buster: String,
    /// Maximum allowed snapshot age in milliseconds before rejection with
    /// [`PersistError::Expired`].
    pub max_age_ms: u64,
    /// Whether to include settled `DomainErr` entries in addition to `Ok` entries (default:
    /// `false`; transient `ProtocolErr` and `StreamPending` entries are never persisted).
    pub include_domain_errors: bool,
}

impl PersistConfig {
    /// Creates a persistence configuration persisting settled `Ok` entries only.
    pub fn new(key: impl Into<String>, buster: impl Into<String>, max_age_ms: u64) -> Self {
        Self {
            key: key.into(),
            buster: buster.into(),
            max_age_ms,
            include_domain_errors: false,
        }
    }

    /// Sets whether settled `DomainErr` entries should also be persisted.
    #[inline]
    pub const fn with_domain_errors(mut self, include: bool) -> Self {
        self.include_domain_errors = include;
        self
    }
}

impl Default for PersistConfig {
    fn default() -> Self {
        Self::new("nv.query.cache", "", DEFAULT_PERSIST_MAX_AGE_MS)
    }
}

/// Sans-I/O binary key-value backend for offline query cache persistence.
pub trait QueryPersister: MaybeSend + MaybeSync + 'static {
    /// Stores `bytes` under `key`, replacing any prior snapshot for that key.
    fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError>;

    /// Loads previously saved bytes for `key`, returning `Ok(None)` if absent.
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError>;

    /// Deletes any persisted snapshot stored under `key` (idempotent if absent).
    fn remove(&self, key: &str) -> Result<(), PersistError>;
}

/// Deterministic in-memory [`QueryPersister`] (`Clone` via shared storage) for native/headless
/// tests and ephemeral sessions.
#[derive(Clone)]
pub struct MemoryPersister {
    entries: Shared<CacheLock<BTreeMap<String, Vec<u8>>>>,
}

impl Default for MemoryPersister {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryPersister {
    /// Creates an empty in-memory persister.
    pub fn new() -> Self {
        Self {
            entries: Shared::new(CacheLock::new(BTreeMap::new())),
        }
    }

    /// Returns the number of stored keys currently held in memory.
    pub fn len(&self) -> usize {
        self.entries.with(|m| m.len())
    }

    /// Returns `true` if no snapshots are currently stored.
    pub fn is_empty(&self) -> bool {
        self.entries.with(|m| m.is_empty())
    }
}

impl QueryPersister for MemoryPersister {
    fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError> {
        self.entries.with(|m| {
            m.insert(key.to_owned(), bytes.to_vec());
        });
        Ok(())
    }

    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
        Ok(self.entries.with(|m| m.get(key).cloned()))
    }

    fn remove(&self, key: &str) -> Result<(), PersistError> {
        self.entries.with(|m| {
            m.remove(key);
        });
        Ok(())
    }
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> QueryClient<T, C> {
    /// Serializes all settled `Ok` cache entries into a compact versioned `NVQP` v1 binary
    /// envelope wrapping `NV0Q` v2 bytes.
    ///
    /// Transient `ProtocolErr`, `DomainErr`, and `StreamPending` entries are excluded by default
    /// so errors from an earlier offline session never poison cold boot. Use
    /// [`Self::persist_bytes_with_options`] to opt in to persisting `DomainErr` entries.
    pub fn persist_bytes(&self, buster: &str, max_age_ms: u64) -> Result<Vec<u8>, PersistError> {
        self.persist_bytes_with_options(buster, max_age_ms, false)
    }

    /// Serializes settled cache entries into an `NVQP` v1 envelope, optionally including settled
    /// `DomainErr` entries (`ProtocolErr` and `StreamPending` are never persisted).
    pub fn persist_bytes_with_options(
        &self,
        buster: &str,
        max_age_ms: u64,
        include_domain_errors: bool,
    ) -> Result<Vec<u8>, PersistError> {
        let (nv0q_bytes, now_ms) = self.dehydrate_for_persist(include_domain_errors)?;
        let saved_at_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
        encode_persist_envelope(buster, saved_at_ms, max_age_ms, &nv0q_bytes)
    }

    /// Validates and restores an `NVQP` v1 offline snapshot into this client with fill-only
    /// monotonic semantics and accurate offline elapsed-time adjustment.
    ///
    /// Rejects corrupt/truncated envelopes, unknown versions, buster mismatches
    /// ([`PersistError::BusterMismatch`]), clock skew ([`PersistError::ClockSkew`]), and expired
    /// snapshots ([`PersistError::Expired`]). Returns the number of entries actually applied.
    pub fn restore_persisted_bytes(
        &self,
        bytes: &[u8],
        expected_buster: &str,
    ) -> Result<usize, PersistError> {
        self.restore_persisted_bytes_inner(bytes, expected_buster, None, false)
    }

    /// Validates and restores an `NVQP` v1 offline snapshot, optionally allowing settled
    /// `DomainErr` entries (`ProtocolErr` and `StreamPending` are always excluded).
    pub fn restore_persisted_bytes_with_options(
        &self,
        bytes: &[u8],
        expected_buster: &str,
        include_domain_errors: bool,
    ) -> Result<usize, PersistError> {
        self.restore_persisted_bytes_inner(bytes, expected_buster, None, include_domain_errors)
    }

    fn restore_persisted_bytes_inner(
        &self,
        bytes: &[u8],
        expected_buster: &str,
        max_age_cap: Option<u64>,
        include_domain_errors: bool,
    ) -> Result<usize, PersistError> {
        let env = decode_persist_envelope(bytes)?;
        if env.buster_hash != buster_hash(expected_buster) {
            return Err(PersistError::BusterMismatch);
        }
        let now_ms = self.inner.clock.now_ms();
        let now_i64 = i64::try_from(now_ms).unwrap_or(i64::MAX);
        if env.saved_at_ms < 0 || env.saved_at_ms > now_i64 {
            return Err(PersistError::ClockSkew {
                saved_at_ms: env.saved_at_ms,
                now_ms,
            });
        }
        let offline_elapsed_ms = now_i64.saturating_sub(env.saved_at_ms) as u64;
        let effective_max_age = match max_age_cap {
            Some(cap) => env.max_age_ms.min(cap),
            None => env.max_age_ms,
        };
        if offline_elapsed_ms > effective_max_age {
            return Err(PersistError::Expired {
                age_ms: offline_elapsed_ms,
                max_age_ms: effective_max_age,
            });
        }
        let applied = self.hydrate_inner(
            env.payload,
            HydrateMode::OfflineRestore {
                extra_age_ms: offline_elapsed_ms,
                include_domain_errors,
            },
            now_ms,
        )?;
        Ok(applied)
    }

    /// Persists the current cache snapshot into `persister` using `cfg`, returning the written
    /// byte count.
    pub fn persist_to<P: QueryPersister>(
        &self,
        persister: &P,
        cfg: &PersistConfig,
    ) -> Result<usize, PersistError> {
        let bytes = self.persist_bytes_with_options(
            &cfg.buster,
            cfg.max_age_ms,
            cfg.include_domain_errors,
        )?;
        persister.save(&cfg.key, &bytes)?;
        Ok(bytes.len())
    }

    /// Loads and restores a previously persisted cache snapshot from `persister` using `cfg`.
    ///
    /// Returns `Ok(0)` when no snapshot is stored under `cfg.key`.
    pub fn restore_from<P: QueryPersister>(
        &self,
        persister: &P,
        cfg: &PersistConfig,
    ) -> Result<usize, PersistError> {
        let Some(bytes) = persister.load(&cfg.key)? else {
            return Ok(0);
        };
        self.restore_persisted_bytes_inner(
            &bytes,
            &cfg.buster,
            Some(cfg.max_age_ms),
            cfg.include_domain_errors,
        )
    }
}
