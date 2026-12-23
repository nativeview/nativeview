//! Process-wide mutex-protected O(1) compiled-module LRU cache shared across `wasmi`, `wasmtime`,
//! and Apple JavaScriptCore guest engines, backed by [`nativeview_store::lru::SlabLru`].
//!
//! Displaced, evicted, and removed values are always dropped strictly outside the mutex lock so
//! engine-specific destructors (such as JSC's `JSValueUnprotect` / `JSGlobalContextRelease`) never
//! run while holding the cache lock.

use core::hash::Hash;
use std::sync::{Mutex, MutexGuard, OnceLock};

use nativeview_store::lru::{FastBuildHasher, SlabLru};

type InnerLru<K, V> = SlabLru<K, V, FastBuildHasher>;

/// Lazily initialized, thread-safe, entry-bounded O(1) LRU cache suitable for `static` globals.
pub(crate) struct LockedModuleLru<K, V> {
    max_entries: usize,
    inner: OnceLock<Mutex<InnerLru<K, V>>>,
}

impl<K, V> LockedModuleLru<K, V> {
    /// Creates an uninitialized static cache handle bounded to `max_entries`.
    pub(crate) const fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            inner: OnceLock::new(),
        }
    }
}

impl<K: Eq + Hash + Clone, V> LockedModuleLru<K, V> {
    #[inline]
    fn lock(&self) -> MutexGuard<'_, InnerLru<K, V>> {
        self.inner
            .get_or_init(|| {
                Mutex::new(SlabLru::with_initial_capacity_and_hasher(
                    self.max_entries,
                    usize::MAX,
                    self.max_entries,
                    FastBuildHasher,
                ))
            })
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Looks up `key`, promoting it to MRU and returning a cloned handle on hit.
    pub(crate) fn get(&self, key: &K) -> Option<V>
    where
        V: Clone,
    {
        self.lock().get(key).cloned()
    }

    /// Inserts `(key, value)` as MRU, dropping any replaced or evicted value outside the lock.
    #[cfg_attr(not(feature = "engine-wasmtime"), allow(dead_code))]
    pub(crate) fn insert(&self, key: K, value: V) {
        let displaced = self.lock().put(key, value);
        drop(displaced);
    }

    /// Removes `key` if present, dropping its value outside the lock.
    #[cfg_attr(not(feature = "engine-wasmtime"), allow(dead_code))]
    pub(crate) fn remove(&self, key: &K) {
        let removed = self.lock().remove(key);
        drop(removed);
    }

    /// Returns a cached value for `key`, or invokes `build` outside the lock and inserts the
    /// result using double-checked locking (dropping any racing duplicate or evicted entry outside
    /// the lock).
    #[cfg_attr(
        not(any(
            feature = "engine-wasmi",
            all(
                feature = "engine-jsc",
                target_vendor = "apple",
                not(target_os = "watchos")
            )
        )),
        allow(dead_code)
    )]
    pub(crate) fn get_or_try_insert<E>(
        &self,
        key: K,
        build: impl FnOnce() -> Result<V, E>,
    ) -> Result<V, E>
    where
        V: Clone,
    {
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }
        let built = build()?;
        let (result, displaced) = {
            let mut guard = self.lock();
            if let Some(existing) = guard.get(&key) {
                (existing.clone(), Some(built))
            } else {
                let evicted = guard.put(key, built.clone()).map(|(_, v)| v);
                (built, evicted)
            }
        };
        drop(displaced);
        Ok(result)
    }

    /// Drops all cached entries (releasing values outside the lock).
    #[cfg(test)]
    #[cfg_attr(not(feature = "engine-wasmtime"), allow(dead_code))]
    pub(crate) fn clear(&self) {
        let mut drained = Vec::new();
        if let Some(mutex) = self.inner.get() {
            let mut guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
            guard.drain_where(|_, _| false, &mut drained);
        }
        drop(drained);
    }
}
