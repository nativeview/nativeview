//! Generalized `wasm32`-clean async resource cache state machine ([`AsyncResourceState`]):
//! a byte-bounded [`SlabLru`], a generation fence for stale async completions, and a bounded
//! failure-backoff table. Callers keep it under their own lock next to their own indices and own
//! job scheduling (deduplication lives in [`super::ResourceWorkerPool`]).

use std::fmt;
use std::hash::{BuildHasher, Hash};

use nativeview_abi::DurationMs;
use nativeview_store::lru::{FastBuildHasher, SlabLru};

use crate::memory_pressure::MemoryTrimOutcome;

use super::clock::ResourceClock;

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

pub struct AsyncResourceState<K, V, S = FastBuildHasher> {
    lru: SlabLru<K, V, S>,
    generation: ResourceGeneration,
    failed_at_ms: SlabLru<K, u64, S>,
    failed_retry: DurationMs,
    clock: ResourceClock,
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
    pub fn new(max_entries: usize, max_bytes: usize, failed_retry: DurationMs, clock: ResourceClock) -> Self {
        Self::with_hasher(max_entries, max_bytes, max_entries.min(64), failed_retry, clock, FastBuildHasher)
    }
}

impl<K, V, S> AsyncResourceState<K, V, S>
where
    K: Eq + Hash + Clone,
    S: BuildHasher + Clone,
{
    pub fn with_hasher(
        max_entries: usize,
        max_bytes: usize,
        initial_cap: usize,
        failed_retry: DurationMs,
        clock: ResourceClock,
        hasher: S,
    ) -> Self {
        Self {
            lru: SlabLru::with_initial_capacity_and_hasher(max_entries, max_bytes, initial_cap.min(max_entries), hasher.clone()),
            generation: ResourceGeneration::INITIAL,
            failed_at_ms: SlabLru::with_initial_capacity_and_hasher(FAILED_MAX_ENTRIES, FAILED_MAX_ENTRIES, 8, hasher),
            failed_retry,
            clock,
        }
    }

    /// The resident entries.
    #[inline]
    pub fn lru(&self) -> &SlabLru<K, V, S> {
        &self.lru
    }

    #[inline]
    pub fn lru_mut(&mut self) -> &mut SlabLru<K, V, S> {
        &mut self.lru
    }

    #[inline]
    pub fn generation(&self) -> ResourceGeneration {
        self.generation
    }

    /// `true` while no purge happened since `generation` was admitted.
    #[inline]
    pub fn is_current(&self, generation: ResourceGeneration) -> bool {
        generation == self.generation
    }

    #[inline]
    pub fn clock(&self) -> &ResourceClock {
        &self.clock
    }

    #[inline]
    pub fn set_clock(&mut self, clock: ResourceClock) {
        self.clock = clock;
    }

    /// While `key` is inside its failure backoff: the clock time (ms) it ends.
    pub fn retry_at_ms(&self, key: &K) -> Option<u64> {
        let retry_at = self.failed_at_ms.peek(key)?.saturating_add(u64::from(self.failed_retry.0));
        (self.clock.now_ms() < retry_at).then_some(retry_at)
    }

    /// Starts `key`'s failure backoff (unreadable or corrupt source, or a value the cache cannot
    /// hold): [`Self::retry_at_ms`] reports it until the backoff ends.
    pub fn record_failure(&mut self, key: K) {
        let now = self.clock.now_ms();
        self.failed_at_ms.insert(key, now, 1);
    }

    /// Evicts everything (handing each entry to `on_evict`), forgets failures, and bumps the
    /// generation so completions of loads started before the purge are discarded. Partial trims
    /// use [`Self::lru_mut`] with the caller's own eviction order.
    pub fn purge(&mut self, on_evict: impl FnMut(u32, K, V)) -> MemoryTrimOutcome {
        self.generation = self.generation.next();
        self.failed_at_ms.clear();
        let bytes_freed = self.lru.live_bytes();
        let entries_evicted = self.lru.trim_to_bytes_with_evict(0, on_evict);
        self.lru.clear();
        MemoryTrimOutcome { bytes_freed, entries_evicted }
    }
}
