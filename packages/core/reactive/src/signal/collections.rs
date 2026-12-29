//! Specialized in-place mutation helpers for `Signal<String>` and `Signal<Vec<T>>`.

use crate::runtime::try_with_pinned_owned_runtime;
use crate::state_slab::{FlatSlice, FlatState, FlatStateOwned, StateSlab};

use super::Signal;

impl<T: FlatState> Signal<T> {
    #[inline(always)]
    fn mutate_slab<R>(
        self,
        fallback: R,
        did_change: impl FnOnce(&R) -> bool,
        mutate: impl FnOnce(&mut StateSlab, u32) -> R,
    ) -> R {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let result = {
                let Ok(mut slab) = rt.state_slab.try_borrow_mut() else {
                    return None;
                };
                if !slab.is_alive(id) {
                    return None;
                }
                mutate(&mut slab, id.index)
            };
            if did_change(&result) {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            Some(result)
        })
        .ok()
        .flatten()
        .unwrap_or(fallback)
    }

    #[inline(always)]
    fn mutate_slab_bool(self, mutate: impl FnOnce(&mut StateSlab, u32) -> bool) -> bool {
        self.mutate_slab(false, |&changed| changed, mutate)
    }
}

impl Signal<String> {
    /// Replaces the stored UTF-8 string in place, returning `true` if the bytes changed.
    #[inline]
    pub fn set_str(self, text: &str) -> bool {
        self.mutate_slab_bool(|slab, idx| slab.set_str_in_place(idx, text))
    }

    /// Appends `suffix` to the stored string in place, returning `true` if non-empty.
    #[inline]
    pub fn push_str(self, suffix: &str) -> bool {
        self.mutate_slab_bool(|slab, idx| slab.push_str_in_place(idx, suffix))
    }

    /// Clears the stored string to empty in place, returning `true` if it was non-empty.
    #[inline]
    pub fn clear(self) -> bool {
        self.mutate_slab_bool(|slab, idx| slab.clear_str_in_place(idx))
    }
}

impl<T: FlatState> Signal<Vec<T>> {
    /// Appends `item` to the flat vector in place and notifies subscribers.
    #[inline]
    pub fn push(self, item: T) {
        let _ = self.mutate_slab_bool(|slab, idx| slab.vec_push(idx, &item));
    }

    /// Removes and returns the last element of the flat vector, notifying subscribers if non-empty.
    #[inline]
    pub fn pop(self) -> Option<T>
    where
        T: FlatStateOwned,
    {
        self.mutate_slab(None, Option::is_some, |slab, idx| slab.vec_pop::<T>(idx))
    }

    /// Replaces the element at `index`, returning `true` if `index` was in bounds and changed.
    #[inline]
    pub fn set_at(self, index: usize, item: T) -> bool {
        self.mutate_slab_bool(|slab, idx| slab.vec_set_at(idx, index, &item))
    }

    /// Clears all elements from the flat vector, returning `true` if it was non-empty.
    #[inline]
    pub fn clear(self) -> bool {
        self.mutate_slab_bool(|slab, idx| slab.vec_clear(idx))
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
