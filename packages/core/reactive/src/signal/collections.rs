//! Specialized in-place mutation helpers for `Signal<String>` and `Signal<Vec<T>>`.

use crate::runtime::try_with_pinned_owned_runtime;
use crate::state_slab::{FlatSlice, FlatState, FlatStateOwned};

use super::Signal;

impl Signal<String> {
    /// Replaces the stored UTF-8 string in place, returning `true` if the bytes changed.
    #[inline]
    pub fn set_str(self, text: &str) -> bool {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return false;
                };
                if !slab.is_alive(id) {
                    return false;
                }
                slab.set_str_in_place(id.index, text)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    /// Appends `suffix` to the stored string in place, returning `true` if non-empty.
    #[inline]
    pub fn push_str(self, suffix: &str) -> bool {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return false;
                };
                if !slab.is_alive(id) {
                    return false;
                }
                slab.push_str_in_place(id.index, suffix)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    /// Clears the stored string to empty in place, returning `true` if it was non-empty.
    #[inline]
    pub fn clear(self) -> bool {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return false;
                };
                if !slab.is_alive(id) {
                    return false;
                }
                slab.clear_str_in_place(id.index)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }
}

impl<T: FlatState> Signal<Vec<T>> {
    /// Appends `item` to the flat vector in place and notifies subscribers.
    #[inline]
    pub fn push(self, item: T) {
        let _ = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return;
                };
                if !slab.is_alive(id) {
                    return;
                }
                slab.vec_push(id.index, &item)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
        });
    }

    /// Removes and returns the last element of the flat vector, notifying subscribers if non-empty.
    #[inline]
    pub fn pop(self) -> Option<T>
    where
        T: FlatStateOwned,
    {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let popped = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return None;
                };
                if !slab.is_alive(id) {
                    return None;
                }
                slab.vec_pop::<T>(id.index)
            };
            if popped.is_some() {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            popped
        })
        .ok()
        .flatten()
    }

    /// Replaces the element at `index`, returning `true` if `index` was in bounds and changed.
    #[inline]
    pub fn set_at(self, index: usize, item: T) -> bool {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return false;
                };
                if !slab.is_alive(id) {
                    return false;
                }
                slab.vec_set_at(id.index, index, &item)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    /// Clears all elements from the flat vector, returning `true` if it was non-empty.
    #[inline]
    pub fn clear(self) -> bool {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return false;
                };
                if !slab.is_alive(id) {
                    return false;
                }
                slab.vec_clear(id.index)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    /// Tracks this signal and returns the current number of elements in the vector.
    #[track_caller]
    #[inline]
    pub fn len(self) -> usize {
        self.with_view(|s: FlatSlice<'_, T>| s.len())
    }

    /// Tracks this signal and returns `true` if the vector contains zero elements.
    #[track_caller]
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}
