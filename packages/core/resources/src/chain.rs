//! Copy-on-write snapshot lists shared by [`crate::AssetSourceChain`], [`crate::DecoderChain`],
//! and [`crate::MemoryPressureHub`].
//!
//! Readers clone one `Arc<[T]>` (a single atomic increment, zero heap bytes) and iterate it with no
//! lock held, so entries may re-entrantly register or unregister while being called and a dispatch
//! never observes a half-applied update or visits an entry twice. Writers rebuild the slice.

use std::sync::{Arc, RwLock};

pub(crate) struct CowList<T> {
    items: RwLock<Arc<[T]>>,
}

impl<T: Clone> CowList<T> {
    pub(crate) fn new(items: impl IntoIterator<Item = T>) -> Self {
        Self {
            items: RwLock::new(items.into_iter().collect()),
        }
    }

    /// The current entries; iterate it without holding any lock.
    #[inline]
    pub(crate) fn snapshot(&self) -> Arc<[T]> {
        Arc::clone(&self.items.read().unwrap_or_else(|e| e.into_inner()))
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.items.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Applies `f` to a copy of the entries and publishes it. The previous slice (and any entry
    /// `f` removed) is dropped after the lock is released.
    pub(crate) fn update<R>(&self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        let mut guard = self.items.write().unwrap_or_else(|e| e.into_inner());
        let mut next = guard.to_vec();
        let result = f(&mut next);
        let previous = std::mem::replace(&mut *guard, next.into());
        drop(guard);
        drop(previous);
        result
    }
}

/// Ordered registry of named extension-point entries with "first `Ok` wins, else first `Err`"
/// dispatch. `register` / `push` / `unregister` evaluate `same` (entries' `name()`) while holding
/// the write lock, so `name()` must not register into the same chain (it is a constant in every
/// implementation); dispatch itself holds no lock.
pub(crate) struct ArcChain<D: ?Sized> {
    entries: CowList<Arc<D>>,
}

/// Entry with a stable deduplication name inside an [`ArcChain`].
pub(crate) trait NamedChainItem {
    fn chain_name(&self) -> &str;
}

impl<D: NamedChainItem + ?Sized> ArcChain<D> {
    /// Inserts `entry` at the front (highest priority), replacing any entry with the same name.
    pub(crate) fn register_named(&self, entry: Arc<D>) {
        self.entries.update(|list| {
            let name = entry.chain_name();
            list.retain(|existing| existing.chain_name() != name);
            list.insert(0, entry);
        });
    }

    /// Appends `entry` at the back (lowest priority), replacing any entry with the same name.
    pub(crate) fn push_named(&self, entry: Arc<D>) {
        self.entries.update(|list| {
            let name = entry.chain_name();
            list.retain(|existing| existing.chain_name() != name);
            list.push(entry);
        });
    }

    /// Removes every entry named `name`; `true` if any was removed.
    pub(crate) fn unregister_named(&self, name: &str) -> bool {
        self.unregister(|existing| existing.chain_name() == name)
    }
}

impl<D: ?Sized> ArcChain<D> {
    pub(crate) fn new(entries: impl IntoIterator<Item = Arc<D>>) -> Self {
        Self {
            entries: CowList::new(entries),
        }
    }

    /// Inserts `entry` at the front (highest priority), replacing every entry `same` matches.
    pub(crate) fn register(&self, entry: Arc<D>, same: impl Fn(&D) -> bool) {
        self.entries.update(|list| {
            list.retain(|existing| !same(existing));
            list.insert(0, entry);
        });
    }

    /// Appends `entry` (lowest priority), replacing every entry `same` matches.
    pub(crate) fn push(&self, entry: Arc<D>, same: impl Fn(&D) -> bool) {
        self.entries.update(|list| {
            list.retain(|existing| !same(existing));
            list.push(entry);
        });
    }

    /// Removes every entry `same` matches; `true` if any was removed.
    pub(crate) fn unregister(&self, same: impl Fn(&D) -> bool) -> bool {
        self.entries.update(|list| {
            let before = list.len();
            list.retain(|existing| !same(existing));
            list.len() != before
        })
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn any(&self, pred: impl Fn(&D) -> bool) -> bool {
        self.entries.snapshot().iter().any(|entry| pred(entry))
    }

    /// Calls `f` on entries in order: the first `Some(Ok(_))` wins; otherwise the first
    /// `Some(Err(_))` is returned, or `None` when every entry declined.
    pub(crate) fn dispatch<R, E>(
        &self,
        mut f: impl FnMut(&D) -> Option<Result<R, E>>,
    ) -> Option<Result<R, E>> {
        let mut first_err = None;
        for entry in self.entries.snapshot().iter() {
            match f(entry) {
                Some(Ok(value)) => return Some(Ok(value)),
                Some(Err(err)) => {
                    first_err.get_or_insert(err);
                }
                None => {}
            }
        }
        first_err.map(Err)
    }
}
