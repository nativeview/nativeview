//! Generalized `wasm32`-clean async resource cache state machine ([`AsyncResourceState`]):
//! a byte-bounded [`SlabLru`], a generation fence for stale async completions, a bounded
//! failure-backoff table, and an in-flight ledger for loads the caller runs itself (loads run on
//! a [`super::ResourceWorkerPool`] are deduplicated by the pool). Callers keep it under their own
//! lock next to their own indices and pass their clock's `now_ms`.

use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasher, Hash};

use nativeview_abi::DurationMs;
use nativeview_store::lru::{FastBuildHasher, SlabLru};

use crate::memory_pressure::MemoryTrimOutcome;

/// Bounded number of keys remembered inside their failure backoff.
const FAILED_MAX_ENTRIES: usize = 256;

/// Cache generation bumped by [`AsyncResourceState::purge`] to fence stale async completions.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceGeneration(pub u64);

impl ResourceGeneration {
    /// Initial generation (`1`, never `0`).
    pub const INITIAL: Self = Self(1);

    /// The next non-zero generation.
    #[inline]
    pub const fn next(self) -> Self {
        match self.0.wrapping_add(1) {
            0 => Self(1),
            next => Self(next),
        }
    }
}

/// Byte-bounded async resource cache state with generation fencing, failure backoff, and
/// in-flight load coalescing.
pub struct AsyncResourceState<K, V, S = FastBuildHasher> {
    lru: SlabLru<K, V, S>,
    generation: ResourceGeneration,
    failed_at_ms: SlabLru<K, u64, S>,
    failed_retry: DurationMs,
    /// Key → start time (ms) of a caller-run load in the current generation.
    in_flight: HashMap<K, u64, S>,
}

impl<K, V, S> fmt::Debug for AsyncResourceState<K, V, S>
where
    K: Eq + Hash + Clone,
    S: BuildHasher,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AsyncResourceState")
            .field("len", &self.lru.len())
            .field("live_bytes", &self.lru.live_bytes())
            .field("generation", &self.generation)
            .finish()
    }
}

impl<K, V> AsyncResourceState<K, V, FastBuildHasher>
where
    K: Eq + Hash + Clone,
{
    /// Creates an [`AsyncResourceState`] capped at `max_entries` and `max_bytes` using [`FastBuildHasher`].
    pub fn new(max_entries: usize, max_bytes: usize, failed_retry: DurationMs) -> Self {
        Self::with_hasher(max_entries, max_bytes, max_entries.min(64), failed_retry, FastBuildHasher)
    }
}

impl<K, V, S> AsyncResourceState<K, V, S>
where
    K: Eq + Hash + Clone,
    S: BuildHasher + Clone,
{
    /// Creates an [`AsyncResourceState`] with an explicit initial capacity and custom `hasher`.
    pub fn with_hasher(
        max_entries: usize,
        max_bytes: usize,
        initial_cap: usize,
        failed_retry: DurationMs,
        hasher: S,
    ) -> Self {
        Self {
            lru: SlabLru::with_initial_capacity_and_hasher(max_entries, max_bytes, initial_cap.min(max_entries), hasher.clone()),
            generation: ResourceGeneration::INITIAL,
            failed_at_ms: SlabLru::with_initial_capacity_and_hasher(FAILED_MAX_ENTRIES, FAILED_MAX_ENTRIES, 8, hasher.clone()),
            failed_retry,
            in_flight: HashMap::with_hasher(hasher),
        }
    }

    /// The resident entries.
    #[inline]
    pub fn lru(&self) -> &SlabLru<K, V, S> {
        &self.lru
    }

    /// Mutable access to the resident [`SlabLru`] cache.
    #[inline]
    pub fn lru_mut(&mut self) -> &mut SlabLru<K, V, S> {
        &mut self.lru
    }

    /// Returns the current cache [`ResourceGeneration`].
    #[inline]
    pub fn generation(&self) -> ResourceGeneration {
        self.generation
    }

    /// `true` while no purge happened since `generation` was admitted.
    #[inline]
    pub fn is_current(&self, generation: ResourceGeneration) -> bool {
        generation == self.generation
    }

    /// While `key` is inside its failure backoff at `now_ms`: the time (ms) it ends.
    pub fn retry_at_ms(&self, key: &K, now_ms: u64) -> Option<u64> {
        let retry_at = self.failed_at_ms.peek(key)?.saturating_add(u64::from(self.failed_retry.0));
        (now_ms < retry_at).then_some(retry_at)
    }

    /// Starts `key`'s failure backoff at `now_ms` (unreadable or corrupt source, or a value the
    /// cache cannot hold) and ends its in-flight load: [`Self::retry_at_ms`] reports it until
    /// the backoff ends.
    pub fn record_failure(&mut self, key: K, now_ms: u64) {
        self.in_flight.remove(&key);
        self.failed_at_ms.insert(key, now_ms, 1);
    }

    /// Forgets `key`'s failure backoff (e.g. after a successful load).
    pub fn clear_failure(&mut self, key: &K) {
        let _ = self.failed_at_ms.remove(key);
    }

    /// Starts a caller-run load of `key` at `now_ms`: `false` while a load of it started in this
    /// generation less than `ttl` ago (coalesce; the TTL un-wedges loads whose owner vanished).
    pub fn begin_load(&mut self, key: K, now_ms: u64, ttl: DurationMs) -> bool {
        if self
            .in_flight
            .get(&key)
            .is_some_and(|&started| now_ms.saturating_sub(started) < u64::from(ttl.0))
        {
            return false;
        }
        self.in_flight.insert(key, now_ms);
        true
    }

    /// Ends `key`'s caller-run load (delivered or cancelled).
    pub fn end_load(&mut self, key: &K) {
        self.in_flight.remove(key);
    }

    /// Evicts everything (handing each entry to `on_evict`), forgets failures, and bumps the
    /// generation so completions of loads started before the purge are discarded. Partial trims
    /// use [`Self::lru_mut`] with the caller's own eviction order.
    pub fn purge(&mut self, on_evict: impl FnMut(u32, K, V)) -> MemoryTrimOutcome {
        self.generation = self.generation.next();
        self.failed_at_ms.clear();
        self.in_flight.clear();
        let bytes_freed = self.lru.live_bytes();
        let entries_evicted = self.lru.trim_to_bytes_with_evict(0, on_evict);
        self.lru.clear();
        MemoryTrimOutcome { bytes_freed, entries_evicted }
    }
}
