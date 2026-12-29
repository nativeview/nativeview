//! Thread-safe byte-budgeted `SlabLru` raster cache shared by TUI plugin leaves
//! (`gauge/tui`, `svg/tui`).

use std::hash::Hash;
use std::sync::{Mutex, MutexGuard};

use nativeview_store::lru::{FastBuildHasher, SlabLru};

/// Locked inner state of a [`TuiRasterCache`].
pub struct TuiRasterCacheState<K, V> {
    /// Underlying bounded byte-budgeted `SlabLru` storage.
    pub lru: SlabLru<K, V, FastBuildHasher>,
    /// Cumulative cache hits.
    pub hits: u64,
    /// Cumulative cache misses.
    pub misses: u64,
}

/// Thread-safe byte-budgeted `SlabLru` cache with hit/miss counters shared by TUI raster
/// [`super::TuiTableSystem`] leaves.
pub struct TuiRasterCache<K, V> {
    inner: Mutex<TuiRasterCacheState<K, V>>,
}

impl<K: Eq + Hash + Clone, V> TuiRasterCache<K, V> {
    /// Creates a cache bounded by `max_entries` (clamped to `>= 1`) and `max_bytes` (clamped to
    /// `>= 4096`).
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let lru = SlabLru::with_initial_capacity_and_hasher(
            cap,
            max_bytes.max(4096),
            cap.min(32),
            FastBuildHasher,
        );
        Self {
            inner: Mutex::new(TuiRasterCacheState { lru, hits: 0, misses: 0 }),
        }
    }

    /// Locks the underlying cache state, recovering cleanly from mutex poisoning.
    #[inline]
    pub fn lock(&self) -> MutexGuard<'_, TuiRasterCacheState<K, V>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Number of currently cached entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.lock().lru.len()
    }

    /// Returns `true` when the cache holds no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Total cached byte footprint.
    #[inline]
    pub fn live_bytes(&self) -> usize {
        self.lock().lru.live_bytes()
    }

    /// Cumulative `(hits, misses)` cache counters.
    #[inline]
    pub fn stats(&self) -> (u64, u64) {
        let g = self.lock();
        (g.hits, g.misses)
    }

    /// Drops all cached entries.
    #[inline]
    pub fn clear(&self) {
        self.lock().lru.clear();
    }

    /// Inserts `value` under `key` with byte cost `byte_cost`.
    #[inline]
    pub fn insert(&self, key: K, value: V, byte_cost: usize) {
        self.lock().lru.insert(key, value, byte_cost);
    }
}
