//! Shared, lock-guarded [`NodeSlotTable`] ([`SharedNodeSlotTable`]).
//!
//! Table systems that keep per-node state reachable from both their commit path and event
//! closures (DOM listeners, microtasks) share one table through an `Arc`. Lock poisoning is
//! recovered: every entry is plain per-node state that a panicking writer cannot leave torn.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::{NodeId, NodeSlotTable};

/// A [`NodeSlotTable`] behind `Arc<Mutex<_>>`; clones share one table.
#[derive(Debug)]
pub struct SharedNodeSlotTable<T>(Arc<Mutex<NodeSlotTable<T>>>);

impl<T> Default for SharedNodeSlotTable<T> {
    #[inline]
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Clone for SharedNodeSlotTable<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> SharedNodeSlotTable<T> {
    /// Locks the table, recovering it from a poisoned lock.
    #[inline]
    pub fn lock(&self) -> MutexGuard<'_, NodeSlotTable<T>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Identity shared by every clone (stable for the table's lifetime), e.g. as an owner key
    /// for work scheduled on the table's behalf.
    #[inline]
    pub fn owner_key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// Number of live entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Returns `true` if the table holds no live entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// Projects `node`'s entry through `f`, or `None` without one.
    #[inline]
    pub fn get_with<R>(&self, node: NodeId, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.lock().get(node).map(f)
    }

    /// Stores `value` for `node`; returns `true` when `node` had no entry before.
    #[inline]
    pub fn insert(&self, node: NodeId, value: T) -> bool {
        self.lock().insert(node, value).is_none()
    }

    /// Stores `value` for `node` when `Some`, removes `node`'s entry when `None`; returns `true`
    /// when a new entry was created.
    #[inline]
    pub fn set(&self, node: NodeId, value: Option<T>) -> bool {
        match value {
            Some(value) => self.insert(node, value),
            None => {
                self.remove(node);
                false
            }
        }
    }

    /// Removes and returns `node`'s entry.
    #[inline]
    pub fn remove(&self, node: NodeId) -> Option<T> {
        self.lock().remove(node)
    }

    /// Drops every entry, keeping the allocated capacity.
    #[inline]
    pub fn clear(&self) {
        self.lock().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_one_table_and_owner_key() {
        let a = SharedNodeSlotTable::<u32>::default();
        let b = a.clone();
        let n = NodeId::new(3, 1);
        assert!(a.insert(n, 7));
        assert!(!b.insert(n, 8));
        assert_eq!(a.get_with(n, |v| *v), Some(8));
        assert_eq!(a.owner_key(), b.owner_key());
        assert_ne!(a.owner_key(), SharedNodeSlotTable::<u32>::default().owner_key());
        assert!(!b.set(n, None));
        assert!(a.is_empty());
        assert!(b.set(n, Some(1)));
        b.clear();
        assert_eq!(a.len(), 0);
    }

    #[test]
    fn a_poisoned_lock_is_recovered() {
        let t = SharedNodeSlotTable::<u32>::default();
        let n = NodeId::new(1, 1);
        let poisoner = t.clone();
        let _ = std::panic::catch_unwind(move || {
            let _guard = poisoner.lock();
            panic!("poison");
        });
        assert!(t.insert(n, 1));
        assert_eq!(t.len(), 1);
    }
}
