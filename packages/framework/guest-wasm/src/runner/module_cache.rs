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
    pub(crate) fn clear(&self) {
        let mut drained = Vec::new();
        if let Some(mutex) = self.inner.get() {
            let mut guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
            guard.drain_where(|_, _| false, &mut drained);
        }
        drop(drained);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::LockedModuleLru;

    static CACHE: LockedModuleLru<u32, Probe> = LockedModuleLru::new(2);
    static DROPS: AtomicU32 = AtomicU32::new(0);
    static DROPS_UNDER_LOCK: AtomicU32 = AtomicU32::new(0);

    /// Records whether the cache lock is free whenever a value is dropped.
    #[derive(Clone)]
    struct Probe(u32);

    impl Drop for Probe {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::Relaxed);
            if CACHE.inner.get().is_some_and(|m| m.try_lock().is_err()) {
                DROPS_UNDER_LOCK.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    #[track_caller]
    fn drops_outside_lock(expected: u32, f: impl FnOnce()) {
        let before = DROPS.load(Ordering::Relaxed);
        f();
        assert_eq!(DROPS.load(Ordering::Relaxed) - before, expected, "drop count");
        assert_eq!(DROPS_UNDER_LOCK.load(Ordering::Relaxed), 0, "value dropped under the lock");
    }

    /// One test, because every case shares the static cache a `Drop` impl can reach.
    #[test]
    fn values_drop_outside_the_lock_on_every_path() {
        let build = |v: u32| move || Ok::<_, ()>(Probe(v));
        drops_outside_lock(0, || CACHE.insert(1, Probe(10)));
        drops_outside_lock(1, || CACHE.insert(1, Probe(11))); // replaced
        CACHE.insert(2, Probe(20));
        drops_outside_lock(1, || CACHE.insert(3, Probe(30))); // evicts 1
        assert!(CACHE.get(&1).is_none());
        drops_outside_lock(1, || CACHE.remove(&2));

        // Fills the free slot, then evicts 3; each call also drops the handle it returned.
        drops_outside_lock(1, || drop(CACHE.get_or_try_insert(4, build(40))));
        drops_outside_lock(2, || drop(CACHE.get_or_try_insert(5, build(50))));
        assert!(CACHE.get(&3).is_none());

        // A racing insert during `build` wins; the duplicate is dropped.
        drops_outside_lock(3, || {
            let won = CACHE.get_or_try_insert(6, || {
                CACHE.insert(6, Probe(60)); // evicts 4
                Ok::<_, ()>(Probe(61))
            });
            assert_eq!(won.unwrap().0, 60);
        });
        assert!(CACHE.get_or_try_insert(7, || Err::<Probe, _>("failed")).is_err());
        assert!(CACHE.get(&7).is_none(), "a failed build is not cached");
        drops_outside_lock(2, || CACHE.clear());
    }
}
