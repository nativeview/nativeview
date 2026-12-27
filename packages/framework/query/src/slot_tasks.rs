//! Per-slot in-flight fetch task tracking used by
//! `nativeview-query-view`.

use crate::{QueryHandle, QuerySlotId};

/// One active provider-owned fetch or retry-backoff task tracked for a query slot.
pub struct SlotTaskEntry<T, W = ()> {
    /// Monotonic sequence ID distinguishing superseded tasks on the same slot.
    pub seq: u64,
    /// Slot generation active when the task was spawned.
    pub slot_gen: u32,
    /// Invalidation version targeted by this fetch task.
    pub inv_ver: u64,
    /// Host task handle (used for cancellation on supersede or teardown).
    pub task: T,
    /// Optional provider-specific companion state.
    pub extra: W,
}

/// Dense table mapping [`QuerySlotId`] indices to their active fetch task entry.
pub struct SlotTaskTable<T, W = ()> {
    entries: Vec<Option<SlotTaskEntry<T, W>>>,
    next_seq: u64,
}

impl<T, W> Default for SlotTaskTable<T, W> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T, W> SlotTaskTable<T, W> {
    /// Creates an empty slot-task table.
    #[inline]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_seq: 1,
        }
    }

    /// Creates an empty slot-task table with pre-reserved capacity.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
            next_seq: 1,
        }
    }

    /// Allocates the next non-zero monotonic task sequence number.
    #[inline]
    pub fn next_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        seq
    }

    /// Returns `true` when an active task is currently tracked for `(handle.slot, handle.generation, inv_ver)`.
    #[inline]
    pub fn has_active_for(&self, handle: QueryHandle, inv_ver: u64) -> bool {
        self.has_active_matching(handle, inv_ver, |_| true)
    }

    /// Returns `true` when an active task is currently tracked for `(handle.slot, handle.generation, inv_ver)`
    /// and its companion `extra` satisfies `pred`.
    #[inline]
    pub fn has_active_matching(
        &self,
        handle: QueryHandle,
        inv_ver: u64,
        pred: impl FnOnce(&W) -> bool,
    ) -> bool {
        self.entries
            .get(handle.slot.index())
            .and_then(Option::as_ref)
            .is_some_and(|entry| {
                entry.slot_gen == handle.generation
                    && entry.inv_ver == inv_ver
                    && pred(&entry.extra)
            })
    }

    /// Mutably borrows the active entry at `slot`, if any.
    #[inline]
    pub fn get_mut(&mut self, slot: QuerySlotId) -> Option<&mut SlotTaskEntry<T, W>> {
        self.entries.get_mut(slot.index()).and_then(Option::as_mut)
    }

    /// Inserts (or replaces) the active entry for `handle.slot`, returning any superseded entry.
    pub fn replace(
        &mut self,
        handle: QueryHandle,
        inv_ver: u64,
        seq: u64,
        task: T,
        extra: W,
    ) -> Option<SlotTaskEntry<T, W>> {
        let idx = handle.slot.index();
        if idx >= self.entries.len() {
            self.entries.resize_with(idx + 1, || None);
        }
        self.entries[idx].replace(SlotTaskEntry {
            seq,
            slot_gen: handle.generation,
            inv_ver,
            task,
            extra,
        })
    }

    /// Removes and returns the entry for `slot` iff its `seq` matches.
    #[inline]
    pub fn take_if_seq(&mut self, slot: QuerySlotId, seq: u64) -> Option<SlotTaskEntry<T, W>> {
        let entry = self.entries.get_mut(slot.index())?;
        if entry.as_ref().is_some_and(|e| e.seq == seq) {
            entry.take()
        } else {
            None
        }
    }

    /// Removes and returns any active entry for `slot`.
    #[inline]
    pub fn take(&mut self, slot: QuerySlotId) -> Option<SlotTaskEntry<T, W>> {
        self.entries.get_mut(slot.index()).and_then(Option::take)
    }

    /// Drains all active entries for teardown cancellation.
    pub fn drain_all(&mut self) -> Vec<SlotTaskEntry<T, W>> {
        self.entries.drain(..).flatten().collect()
    }

    /// Drains and returns every active entry satisfying `pred`, leaving non-matching entries intact.
    pub fn drain_matching(
        &mut self,
        mut pred: impl FnMut(&SlotTaskEntry<T, W>) -> bool,
    ) -> Vec<SlotTaskEntry<T, W>> {
        let mut drained = Vec::new();
        for slot in &mut self.entries {
            if slot.as_ref().is_some_and(&mut pred)
                && let Some(entry) = slot.take()
            {
                drained.push(entry);
            }
        }
        drained
    }
}
