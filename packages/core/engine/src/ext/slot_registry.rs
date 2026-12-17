//! Lazily boxed `TableSlot`-indexed plugin registry shared by rendering backends
//! (`[INV:zero-overhead-component-dispatch]`).
//!
//! Keeps `registered_mask: u128` inline (so empty registries occupy 32 B and pay a single branch
//! with zero pointer indirection) and allocates the cold `MAX_TABLE_SLOTS` slot/order/watcher
//! tables on the heap on the first [`SlotRegistry::register`] call.

use nativeview_abi::table::MAX_TABLE_SLOTS;
use nativeview_store::{TableSet, TableSlot};

const _: () = assert!(MAX_TABLE_SLOTS == 128, "SlotRegistry bitmasks assume 128 table slots");

/// The `NV_EVENT_WINDOW_HOST_ENVIRONMENT` host-event batch of a host rendering with `toolkit`
/// (`NV_HOST_TOOLKIT_*`) whose backend registry realizes the tables in `realized` (its
/// [`SlotRegistry::order_slots`]): each slot reports its `TableDesc::key`, so the list always
/// matches what is registered (a slot no table was registered for has no key to report).
pub fn host_environment_batch(toolkit: u32, realized: &[TableSlot]) -> Vec<u8> {
    let keys: Vec<u64> = realized.iter().filter_map(|&slot| nativeview_store::try_desc(slot)).map(|d| d.key.0).collect();
    nativeview_abi::host_environment_batch(toolkit, &keys)
}

struct SlotStorage<T> {
    slots: [Option<T>; MAX_TABLE_SLOTS],
    order: [TableSlot; MAX_TABLE_SLOTS],
    order_len: u8,
    watches_slot_masks: [u128; MAX_TABLE_SLOTS],
}

impl<T> SlotStorage<T> {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            order: [TableSlot(0); MAX_TABLE_SLOTS],
            order_len: 0,
            watches_slot_masks: [0; MAX_TABLE_SLOTS],
        }
    }
}

/// Zero-allocation iterator over registered entries in [`SlotRegistry`] order.
pub struct SlotRegistryIter<'a, T> {
    slots: Option<&'a [Option<T>; MAX_TABLE_SLOTS]>,
    order: std::slice::Iter<'a, TableSlot>,
}

impl<T> SlotRegistryIter<'_, T> {
    /// Returns `true` when no entries remain in this iterator.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.order.len() == 0
    }
}

impl<'a, T> Iterator for SlotRegistryIter<'a, T> {
    type Item = &'a T;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let slots = self.slots?;
        self.order
            .find_map(|s| slots.get(usize::from(s.0))?.as_ref())
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.order.size_hint()
    }
}

impl<T> ExactSizeIterator for SlotRegistryIter<'_, T> {}

/// Zero-allocation iterator over entries matching a `u128` slot mask in [`SlotRegistry`] order.
pub struct MaskedSlotsIter<'a, T> {
    storage: Option<&'a SlotStorage<T>>,
    remaining: u128,
    order_idx: usize,
}

impl<'a, T> Iterator for MaskedSlotsIter<'a, T> {
    type Item = &'a T;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let storage = self.storage?;
        if self.remaining.is_power_of_two() {
            let idx = self.remaining.trailing_zeros() as usize;
            self.remaining = 0;
            return storage.slots.get(idx)?.as_ref();
        }
        let len = usize::from(storage.order_len);
        while self.order_idx < len {
            let slot = storage.order[self.order_idx];
            self.order_idx += 1;
            let bit = slot.bit();
            if (self.remaining & bit) != 0 {
                self.remaining &= !bit;
                if let Some(item) = storage.slots[usize::from(slot.0)].as_ref() {
                    return Some(item);
                }
            }
        }
        self.remaining = 0;
        None
    }
}

/// Generic `TableSlot`-indexed registry with inline `u128` presence mask, lazy boxed cold storage,
/// custom insertion ordering, cross-slot watcher bitmasks, and O(1) 0/1-bit mask dispatch.
pub struct SlotRegistry<T> {
    registered_mask: u128,
    storage: Option<Box<SlotStorage<T>>>,
}

impl<T> Default for SlotRegistry<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SlotRegistry<T> {
    /// Creates an empty registry with zero heap allocation.
    #[inline]
    pub const fn new() -> Self {
        Self {
            registered_mask: 0,
            storage: None,
        }
    }

    /// Bitmask of registered slots currently present on `node` (zero-branch fast path when empty).
    #[inline]
    pub fn active_mask(&self, store: &nativeview_store::NodeStore, node: nativeview_store::NodeId) -> u128 {
        if self.registered_mask == 0 {
            0
        } else {
            store.node_tables(node).raw() & self.registered_mask
        }
    }

    /// Registers `item` at `slot`, appending at the end of iteration order.
    ///
    /// Replaces any existing entry at `slot` (clearing its previous watcher masks and order
    /// position) and returns `true` when an existing entry was replaced.
    ///
    /// # Panics
    ///
    /// Panics if `slot.0 as usize >= MAX_TABLE_SLOTS` (including [`TableSlot::NONE`]).
    pub fn register(&mut self, slot: TableSlot, item: T, watched: TableSet) -> bool {
        self.register_ordered(slot, item, watched, |_| false)
    }

    /// Registers `item` at `slot`, inserting it before the first existing entry for which
    /// `insert_before(existing)` returns `true` (or at the end otherwise).
    ///
    /// Replaces any existing entry at `slot` (clearing its previous watcher masks and order
    /// position) and returns `true` when an existing entry was replaced.
    ///
    /// # Panics
    ///
    /// Panics if `slot.0 as usize >= MAX_TABLE_SLOTS` (including [`TableSlot::NONE`]).
    pub fn register_ordered(
        &mut self,
        slot: TableSlot,
        item: T,
        watched: TableSet,
        mut insert_before: impl FnMut(&T) -> bool,
    ) -> bool {
        assert!(
            (slot.0 as usize) < MAX_TABLE_SLOTS,
            "TableSlot({}) out of range (MAX_TABLE_SLOTS = {MAX_TABLE_SLOTS})",
            slot.0,
        );
        let idx = usize::from(slot.0);
        let bit = slot.bit();
        let storage = self
            .storage
            .get_or_insert_with(|| Box::new(SlotStorage::new()));
        let replaced = (self.registered_mask & bit) != 0;
        if replaced {
            let len = usize::from(storage.order_len);
            if let Some(pos) = storage.order[..len].iter().position(|&s| s == slot) {
                storage.order.copy_within(pos + 1..len, pos);
                storage.order_len -= 1;
            }
            for mask in &mut storage.watches_slot_masks {
                *mask &= !bit;
            }
        }
        for w in TableSet(watched.raw() & !bit).iter_slots() {
            if let Some(mask) = storage.watches_slot_masks.get_mut(usize::from(w.0)) {
                *mask |= bit;
            }
        }
        storage.slots[idx] = Some(item);
        let len = usize::from(storage.order_len);
        let insert_at = storage.order[..len]
            .iter()
            .position(|&s| {
                storage.slots[usize::from(s.0)]
                    .as_ref()
                    .is_some_and(&mut insert_before)
            })
            .unwrap_or(len);
        storage.order.copy_within(insert_at..len, insert_at + 1);
        storage.order[insert_at] = slot;
        storage.order_len += 1;
        self.registered_mask |= bit;
        replaced
    }

    /// Removes any entry registered at `slot` (clearing its order entry and watcher masks),
    /// returning the removed value if present.
    pub fn unregister(&mut self, slot: TableSlot) -> Option<T> {
        let idx = usize::from(slot.0);
        if idx >= MAX_TABLE_SLOTS {
            return None;
        }
        let bit = slot.bit();
        if (self.registered_mask & bit) == 0 {
            return None;
        }
        self.registered_mask &= !bit;
        let storage = self.storage.as_deref_mut()?;
        let len = usize::from(storage.order_len);
        if let Some(pos) = storage.order[..len].iter().position(|&s| s == slot) {
            storage.order.copy_within(pos + 1..len, pos);
            storage.order_len -= 1;
        }
        for mask in &mut storage.watches_slot_masks {
            *mask &= !bit;
        }
        storage.slots[idx].take()
    }

    /// Returns `true` when no slots are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.registered_mask == 0
    }

    /// Returns the number of registered slot entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.storage
            .as_deref()
            .map_or(0, |s| usize::from(s.order_len))
    }

    /// Returns the `u128` bitmask of all registered table slots.
    #[inline]
    pub fn registered_mask(&self) -> u128 {
        self.registered_mask
    }

    /// Returns the registered entry at `slot`, or `None` if unregistered or out of range
    /// (including [`TableSlot::NONE`]).
    #[inline]
    pub fn get(&self, slot: TableSlot) -> Option<&T> {
        let storage = self.storage.as_deref()?;
        storage.slots.get(usize::from(slot.0))?.as_ref()
    }

    /// Returns the `u128` bitmask of registered slots watching changes to `slot`, or `0` when
    /// none watch it or `slot` is out of range (including [`TableSlot::NONE`]).
    #[inline]
    pub fn watchers_of(&self, slot: TableSlot) -> u128 {
        self.storage
            .as_deref()
            .and_then(|s| s.watches_slot_masks.get(usize::from(slot.0)).copied())
            .unwrap_or(0)
    }

    /// Registered slots in registry iteration order.
    #[inline]
    pub fn order_slots(&self) -> &[TableSlot] {
        self.storage
            .as_deref()
            .map_or(&[], |s| &s.order[..usize::from(s.order_len)])
    }

    /// Iterates every registered entry in registry order.
    #[inline]
    pub fn iter(&self) -> SlotRegistryIter<'_, T> {
        match self.storage.as_deref() {
            Some(s) => SlotRegistryIter {
                slots: Some(&s.slots),
                order: s.order[..usize::from(s.order_len)].iter(),
            },
            None => SlotRegistryIter {
                slots: None,
                order: [].iter(),
            },
        }
    }

    /// Iterates registered entries whose slot bit is set in `mask`, in registry order.
    #[inline]
    pub fn iter_masked(&self, mask: u128) -> MaskedSlotsIter<'_, T> {
        let active = mask & self.registered_mask;
        MaskedSlotsIter {
            storage: if active != 0 { self.storage.as_deref() } else { None },
            remaining: active,
            order_idx: 0,
        }
    }

    /// Returns the first `Some(R)` returned by `f` across `mask` in registry order
    /// (0-bit and 1-bit fast paths).
    #[inline]
    pub fn find_map_in_mask<R>(
        &self,
        mask: u128,
        mut f: impl FnMut(&T) -> Option<R>,
    ) -> Option<R> {
        let active = mask & self.registered_mask;
        if active == 0 {
            return None;
        }
        let storage = self.storage.as_deref()?;
        if active.is_power_of_two() {
            return storage
                .slots
                .get(active.trailing_zeros() as usize)?
                .as_ref()
                .and_then(f);
        }
        let mut rem = active;
        for &slot in &storage.order[..usize::from(storage.order_len)] {
            let bit = slot.bit();
            if (rem & bit) != 0 {
                if let Some(v) = storage.slots[usize::from(slot.0)].as_ref().and_then(&mut f) {
                    return Some(v);
                }
                rem &= !bit;
                if rem == 0 {
                    break;
                }
            }
        }
        None
    }

    /// Invokes `f` for each registered entry in `mask` in registry order (0/1-bit fast path).
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, mut f: impl FnMut(&T)) {
        let _ = self.find_map_in_mask(mask, |item| {
            f(item);
            Option::<()>::None
        });
    }

    /// Returns `true` if `f` returns `true` for any registered entry in `mask` (0/1-bit fast path).
    #[inline]
    pub fn any_in_mask(&self, mask: u128, mut f: impl FnMut(&T) -> bool) -> bool {
        self.find_map_in_mask(mask, |item| f(item).then_some(()))
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_registry_is_compact_and_safe_for_out_of_range_slots() {
        assert!(
            std::mem::size_of::<SlotRegistry<usize>>() <= 32,
            "inline SlotRegistry must stay compact (<= 32 B), got {} B",
            std::mem::size_of::<SlotRegistry<usize>>()
        );
        let reg = SlotRegistry::<usize>::new();
        assert!(reg.is_empty());
        assert_eq!(reg.len(), 0);
        assert_eq!(reg.get(TableSlot::NONE), None);
        assert_eq!(reg.get(TableSlot(MAX_TABLE_SLOTS as u8)), None);
        assert_eq!(reg.watchers_of(TableSlot::NONE), 0);
        assert_eq!(reg.watchers_of(TableSlot(MAX_TABLE_SLOTS as u8)), 0);
        assert_eq!(reg.iter().len(), 0);
        assert_eq!(reg.iter_masked(u128::MAX).count(), 0);
        assert!(!reg.any_in_mask(u128::MAX, |_| true));
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn register_rejects_table_slot_none() {
        let mut reg = SlotRegistry::new();
        reg.register(TableSlot::NONE, 1u32, TableSet::EMPTY);
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn register_rejects_max_table_slots() {
        let mut reg = SlotRegistry::new();
        reg.register(TableSlot(MAX_TABLE_SLOTS as u8), 1u32, TableSet::EMPTY);
    }

    #[test]
    fn register_ordered_and_replacement_clear_stale_watchers() {
        let mut reg = SlotRegistry::new();
        let s1 = TableSlot(1);
        let s2 = TableSlot(2);
        let w_old = TableSlot(10);
        let w_new = TableSlot(11);

        assert!(!reg.register_ordered(s1, (10u8, "a"), TableSet(w_old.bit()), |e| e.0 < 10));
        assert!(!reg.register_ordered(s2, (20u8, "b"), TableSet::EMPTY, |e| e.0 < 20));
        assert_eq!(reg.order_slots(), &[s2, s1]);
        assert_eq!(reg.watchers_of(w_old), s1.bit());
        assert_eq!(reg.get(TableSlot::NONE), None);
        assert_eq!(reg.watchers_of(TableSlot::NONE), 0);

        // Replacing s1 with higher priority and narrower watchers must clear w_old and re-sort.
        assert!(reg.register_ordered(s1, (30u8, "a2"), TableSet(w_new.bit()), |e| e.0 < 30));
        assert_eq!(reg.order_slots(), &[s1, s2]);
        assert_eq!(reg.watchers_of(w_old), 0);
        assert_eq!(reg.watchers_of(w_new), s1.bit());
        assert_eq!(reg.get(s1), Some(&(30, "a2")));

        let mut seen = Vec::new();
        reg.for_each_in_mask(s1.bit() | s2.bit(), |e| seen.push(e.1));
        assert_eq!(seen, vec!["a2", "b"]);
        assert_eq!(reg.find_map_in_mask(s1.bit() | s2.bit(), |e| Some(e.1)), Some("a2"));
        assert!(reg.any_in_mask(s2.bit(), |e| e.1 == "b"));
        assert!(!reg.any_in_mask(TableSlot(99).bit(), |_| true));
    }

    #[test]
    fn unregister_clears_watchers_compacts_order_and_allows_reregister() {
        let mut reg = SlotRegistry::new();
        let s1 = TableSlot(1);
        let s2 = TableSlot(2);
        let s3 = TableSlot(3);
        let w_shared = TableSlot(20);
        let w_only_s1 = TableSlot(21);

        // Out-of-range and empty unregister are safe no-ops.
        assert_eq!(reg.unregister(TableSlot::NONE), None);
        assert_eq!(reg.unregister(TableSlot(MAX_TABLE_SLOTS as u8)), None);
        assert_eq!(reg.unregister(s1), None);

        reg.register(s1, "one", TableSet(w_shared.bit() | w_only_s1.bit()));
        reg.register(s2, "two", TableSet(w_shared.bit()));
        reg.register(s3, "three", TableSet::EMPTY);
        assert_eq!(reg.order_slots(), &[s1, s2, s3]);
        assert_eq!(reg.watchers_of(w_shared), s1.bit() | s2.bit());
        assert_eq!(reg.watchers_of(w_only_s1), s1.bit());

        // Unregistering s1 clears its exclusive watcher, preserves s2's shared watcher, compacts order.
        assert_eq!(reg.unregister(s1), Some("one"));
        assert_eq!(reg.unregister(s1), None);
        assert_eq!(reg.len(), 2);
        assert_eq!(reg.get(s1), None);
        assert_eq!(reg.order_slots(), &[s2, s3]);
        assert_eq!(reg.registered_mask(), s2.bit() | s3.bit());
        assert_eq!(reg.watchers_of(w_only_s1), 0);
        assert_eq!(reg.watchers_of(w_shared), s2.bit());

        // Re-registering s1 restores membership, watchers, and order.
        assert!(!reg.register(s1, "one-again", TableSet(w_only_s1.bit())));
        assert_eq!(reg.len(), 3);
        assert_eq!(reg.order_slots(), &[s2, s3, s1]);
        assert_eq!(reg.get(s1), Some(&"one-again"));
        assert_eq!(reg.watchers_of(w_only_s1), s1.bit());

        // Removing all remaining slots leaves registry empty.
        assert_eq!(reg.unregister(s2), Some("two"));
        assert_eq!(reg.unregister(s3), Some("three"));
        assert_eq!(reg.unregister(s1), Some("one-again"));
        assert!(reg.is_empty());
        assert_eq!(reg.len(), 0);
        assert!(reg.order_slots().is_empty());
        assert_eq!(reg.watchers_of(w_shared), 0);
        assert_eq!(reg.watchers_of(w_only_s1), 0);
    }
}
