//! O(1) keyed reactive selector: maps each subscribed key `K` to one `LocalSignal<bool>` owned by
//! a root scope so changing the active key notifies only the previous and next keys (2 signals)
//! instead of waking every subscriber.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;

use nativeview_reactive::{in_scope, LocalSignal, ScopeId, StoredValue};

/// `Copy` keyed selector holding one `LocalSignal<bool>` per watched key `K`.
pub(crate) struct KeyedSelector<K: Eq + Hash + Clone + 'static> {
    root_scope: ScopeId,
    current: StoredValue<RefCell<K>>,
    signals: StoredValue<RefCell<HashMap<K, LocalSignal<bool>>>>,
}

impl<K: Eq + Hash + Clone + 'static> Clone for KeyedSelector<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Eq + Hash + Clone + 'static> Copy for KeyedSelector<K> {}

impl<K: Eq + Hash + Clone + 'static> KeyedSelector<K> {
    /// Creates a selector owned by `root_scope` initialized with `initial`.
    pub(crate) fn new(root_scope: ScopeId, initial: K) -> Self {
        Self {
            root_scope,
            current: StoredValue::new(RefCell::new(initial)),
            signals: StoredValue::new(RefCell::new(HashMap::new())),
        }
    }

    /// Returns the fine-grained `LocalSignal<bool>` for `key` (creating it in `root_scope` on
    /// first use).
    pub(crate) fn signal_for(&self, key: &K) -> LocalSignal<bool> {
        let root_scope = self.root_scope;
        self.signals.with(|cell| {
            let mut map = cell.borrow_mut();
            if let Some(&sig) = map.get(key) {
                return sig;
            }
            let active = self.current.with(|c| *c.borrow() == *key);
            let sig = in_scope(root_scope, || LocalSignal::new(active));
            map.insert(key.clone(), sig);
            sig
        })
    }

    /// Updates the active key to `next`, flipping only the old and new key signals if changed.
    /// Returns `true` when the active key changed.
    pub(crate) fn set(&self, next: K) -> bool {
        let changed = self.current.with(|c| *c.borrow() != next);
        if !changed {
            return false;
        }
        let prev = self
            .current
            .with(|c| std::mem::replace(&mut *c.borrow_mut(), next.clone()));
        self.signals.with(|cell| {
            let map = cell.borrow();
            if let Some(&old_sig) = map.get(&prev) {
                old_sig.set(false);
            }
            if let Some(&new_sig) = map.get(&next) {
                new_sig.set(true);
            }
        });
        true
    }
}
