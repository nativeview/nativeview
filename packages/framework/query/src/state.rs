//! Pure in-memory `CacheState` backing [`crate::QueryClient`]: hot/cold dense slabs, intrusive
//! hash-collision chain, `TagIndex` ownership, active/dirty slot queues, and bounded GC.

use std::collections::HashMap;

use bytes::Bytes;
use nativeview_rpc::{ProcId, Tag64};

use core::task::Waker;

use crate::slab::{
    QueryMeta, QueryPayload, QuerySlotId, TagIndex, FLAG_HYDRATED, FLAG_IN_DIRTY_QUEUE,
    FLAG_IS_FETCHING, FLAG_IS_INVALIDATED, FLAG_REFETCH_ON_FOCUS, FLAG_REFETCH_ON_RECONNECT,
    FLAG_STREAM_PENDING, FLAG_SUBSCRIBED_ALL, NONE_IDX,
};
use crate::types::{IdentityBuildHasher, QueryHandle, QueryOptions};

/// Callback invoked when the query cache marks one or more slots dirty.
#[cfg(not(target_arch = "wasm32"))]
pub type WakeCallback = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Callback invoked when the query cache marks one or more slots dirty.
#[cfg(target_arch = "wasm32")]
pub type WakeCallback = std::rc::Rc<dyn Fn()>;

/// Tracks reference counts of [`Tag64`]s attached to active (mounted) query slots and coalesces
/// `0 -> 1` / `1 -> 0` transitions into net pending deltas for server-push subscription bridges.
pub(crate) struct ActiveTagTracker {
    counts: HashMap<Tag64, u32, IdentityBuildHasher>,
    pending_deltas: HashMap<Tag64, i8, IdentityBuildHasher>,
    subscribed_all_count: usize,
}

impl ActiveTagTracker {
    pub(crate) fn new() -> Self {
        Self {
            counts: HashMap::with_hasher(IdentityBuildHasher),
            pending_deltas: HashMap::with_hasher(IdentityBuildHasher),
            subscribed_all_count: 0,
        }
    }

    pub(crate) fn inc_tag(&mut self, tag: Tag64) -> bool {
        let entry = self.counts.entry(tag).or_insert(0);
        let was_zero = *entry == 0;
        *entry = entry.saturating_add(1);
        if was_zero {
            if self.pending_deltas.get(&tag) == Some(&-1) {
                self.pending_deltas.remove(&tag);
            } else {
                self.pending_deltas.insert(tag, 1);
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn dec_tag(&mut self, tag: Tag64) -> bool {
        let Some(cnt) = self.counts.get_mut(&tag) else {
            return false;
        };
        *cnt = cnt.saturating_sub(1);
        if *cnt == 0 {
            self.counts.remove(&tag);
            if self.pending_deltas.get(&tag) == Some(&1) {
                self.pending_deltas.remove(&tag);
            } else {
                self.pending_deltas.insert(tag, -1);
            }
            true
        } else {
            false
        }
    }

    #[inline]
    pub(crate) fn inc_subscribed_all(&mut self) -> bool {
        let was_zero = self.subscribed_all_count == 0;
        self.subscribed_all_count += 1;
        was_zero
    }

    #[inline]
    pub(crate) fn dec_subscribed_all(&mut self) -> bool {
        let was_one = self.subscribed_all_count == 1;
        self.subscribed_all_count = self.subscribed_all_count.saturating_sub(1);
        was_one
    }

    #[inline]
    pub(crate) fn has_subscribed_all(&self) -> bool {
        self.subscribed_all_count > 0
    }

    #[inline]
    pub(crate) fn active_len(&self) -> usize {
        self.counts.len()
    }

    pub(crate) fn snapshot_into(&self, out: &mut Vec<Tag64>) -> bool {
        out.clear();
        out.extend(self.counts.keys().copied());
        self.subscribed_all_count > 0
    }

    pub(crate) fn drain_deltas(&mut self, added: &mut Vec<Tag64>, removed: &mut Vec<Tag64>) {
        added.clear();
        removed.clear();
        for (tag, delta) in self.pending_deltas.drain() {
            if delta > 0 {
                added.push(tag);
            } else if delta < 0 {
                removed.push(tag);
            }
        }
    }
}

pub(crate) struct CacheState {
    pub metas: Vec<QueryMeta>,
    pub payloads: Vec<QueryPayload>,
    pub free_slots: Vec<QuerySlotId>,
    pub key_index: HashMap<u64, u32, IdentityBuildHasher>,
    pub tags: TagIndex,
    pub active_tags: ActiveTagTracker,
    pub active_slots: Vec<QuerySlotId>,
    pub dirty_slots: Vec<QuerySlotId>,
    pub wildcard_epoch: u32,
    pub wildcard_invalidated_at_ms: i64,
    pub next_mutation_id: u64,
    pub gc_cursor: usize,
    pub live_count: usize,
    pub subscribed_all_count: usize,
    /// Live slots carrying `FLAG_STREAM_PENDING`; maintained exclusively through
    /// [`Self::set_stream_pending`] / [`Self::clear_stream_pending`] / [`Self::evict_slot`].
    pub stream_pending_count: usize,
    pub wake_cb: Option<WakeCallback>,
    pub wake_cb_id: u64,
    pub tag_interest_cb: Option<WakeCallback>,
    pub tag_interest_cb_id: u64,
    pub sync_cb: Option<crate::sync::SyncEventCallback>,
    pub sync_cb_id: u64,
}

impl CacheState {
    pub(crate) fn new() -> Self {
        Self {
            metas: Vec::new(),
            payloads: Vec::new(),
            free_slots: Vec::new(),
            key_index: HashMap::with_hasher(IdentityBuildHasher),
            tags: TagIndex::default(),
            active_tags: ActiveTagTracker::new(),
            active_slots: Vec::new(),
            dirty_slots: Vec::new(),
            wildcard_epoch: 0,
            wildcard_invalidated_at_ms: i64::MIN,
            next_mutation_id: 1,
            gc_cursor: 0,
            live_count: 0,
            subscribed_all_count: 0,
            stream_pending_count: 0,
            wake_cb: None,
            wake_cb_id: 0,
            tag_interest_cb: None,
            tag_interest_cb_id: 0,
            sync_cb: None,
            sync_cb_id: 0,
        }
    }

    /// Attaches `tags` (or `FLAG_SUBSCRIBED_ALL`) to an existing live slot, updating active tag
    /// refcounts if the slot already has active subscribers. Returns `true` if any active tag or
    /// `subscribed_all` transitioned `0 -> 1`.
    pub(crate) fn attach_slot_tags(
        &mut self,
        slot: QuerySlotId,
        tags: &[Tag64],
        overflow_all: bool,
    ) -> bool {
        let idx = slot.index();
        let is_active = self.metas[idx].subscriber_count > 0;
        let mut changed = false;
        if overflow_all {
            if (self.metas[idx].flags & FLAG_SUBSCRIBED_ALL) == 0 {
                self.metas[idx].flags |= FLAG_SUBSCRIBED_ALL;
                self.subscribed_all_count += 1;
                if is_active && self.active_tags.inc_subscribed_all() {
                    changed = true;
                }
            }
        } else if !tags.is_empty() {
            let mut first_edge = self.metas[idx].first_tag_edge;
            let active_tags = &mut self.active_tags;
            self.tags.attach_tags_with(slot, &mut first_edge, tags, |tag| {
                if is_active && active_tags.inc_tag(tag) {
                    changed = true;
                }
            });
            self.metas[idx].first_tag_edge = first_edge;
        }
        changed
    }

    /// Increments `subscriber_count` for `slot`, registering active slot and tag refcounts on
    /// `0 -> 1`. Returns `true` if any active tag or `subscribed_all` transitioned `0 -> 1`.
    pub(crate) fn activate_slot(&mut self, slot: QuerySlotId) -> bool {
        let idx = slot.index();
        let meta = &mut self.metas[idx];
        let was_zero = meta.subscriber_count == 0;
        meta.subscriber_count = meta
            .subscriber_count
            .checked_add(1)
            .expect("query subscriber_count overflowed u32");
        if !was_zero {
            return false;
        }
        let pos = self.active_slots.len() as u32;
        self.active_slots.push(slot);
        self.payloads[idx].active_pos = pos;
        let first_edge = self.metas[idx].first_tag_edge;
        let sub_all = (self.metas[idx].flags & FLAG_SUBSCRIBED_ALL) != 0;
        let active_tags = &mut self.active_tags;
        let mut changed = false;
        self.tags.for_each_tag_of_slot(first_edge, |tag| {
            if active_tags.inc_tag(tag) {
                changed = true;
            }
        });
        if sub_all && active_tags.inc_subscribed_all() {
            changed = true;
        }
        changed
    }

    /// Decrements `subscriber_count` for `slot`, unregistering active slot and tag refcounts on
    /// `1 -> 0`. Returns `true` if any active tag or `subscribed_all` transitioned `1 -> 0`.
    pub(crate) fn deactivate_slot(&mut self, slot: QuerySlotId, now_ms: u64) -> bool {
        let idx = slot.index();
        let meta = &mut self.metas[idx];
        let was_active = meta.subscriber_count > 0;
        meta.subscriber_count = meta.subscriber_count.saturating_sub(1);
        if !was_active || meta.subscriber_count > 0 {
            return false;
        }
        let pos = self.payloads[idx].active_pos;
        if pos != NONE_IDX {
            let pos_usize = pos as usize;
            self.active_slots.swap_remove(pos_usize);
            if let Some(&moved) = self.active_slots.get(pos_usize) {
                self.payloads[moved.index()].active_pos = pos;
            }
            self.payloads[idx].active_pos = NONE_IDX;
        }
        self.payloads[idx].last_inactive_ms = now_ms;
        let first_edge = self.metas[idx].first_tag_edge;
        let sub_all = (self.metas[idx].flags & FLAG_SUBSCRIBED_ALL) != 0;
        let active_tags = &mut self.active_tags;
        let mut changed = false;
        self.tags.for_each_tag_of_slot(first_edge, |tag| {
            if active_tags.dec_tag(tag) {
                changed = true;
            }
        });
        if sub_all && active_tags.dec_subscribed_all() {
            changed = true;
        }
        changed
    }

    #[inline]
    pub(crate) fn is_live(&self, handle: QueryHandle) -> bool {
        let idx = handle.slot.index();
        self.metas
            .get(idx)
            .is_some_and(|m| !m.is_free() && m.slot_gen == handle.generation)
    }

    pub(crate) fn lookup_slot(
        &self,
        proc_id: ProcId,
        key_hash: u64,
        encoded_args: &[u8],
    ) -> Option<QuerySlotId> {
        let mut cur = self.key_index.get(&key_hash).copied().unwrap_or(NONE_IDX);
        while cur != NONE_IDX {
            let meta = &self.metas[cur as usize];
            if meta.proc_id == proc_id
                && meta.args_hash == key_hash
                && self.payloads[cur as usize].encoded_args.as_ref() == encoded_args
            {
                return Some(QuerySlotId(cur));
            }
            cur = meta.hash_next;
        }
        None
    }

    /// Marks slot `idx` as awaiting an SSR stream chunk (`FLAG_STREAM_PENDING | FLAG_IS_FETCHING`).
    pub(crate) fn set_stream_pending(&mut self, idx: usize) {
        let meta = &mut self.metas[idx];
        if !meta.is_stream_pending() {
            self.stream_pending_count += 1;
        }
        meta.flags |= FLAG_IS_FETCHING | FLAG_STREAM_PENDING;
    }

    /// Clears `FLAG_STREAM_PENDING` (plus `also_clear`) on slot `idx`, returning whether the slot
    /// was stream-pending.
    pub(crate) fn clear_stream_pending(&mut self, idx: usize, also_clear: u16) -> bool {
        let meta = &mut self.metas[idx];
        let was_pending = meta.is_stream_pending();
        if was_pending {
            self.stream_pending_count = self.stream_pending_count.saturating_sub(1);
        }
        meta.flags &= !(FLAG_STREAM_PENDING | also_clear);
        was_pending
    }

    /// Releases every live stream-pending slot (`FLAG_STREAM_PENDING | FLAG_IS_FETCHING`),
    /// draining its waiters and marking it dirty. O(1) when no slot is stream-pending.
    pub(crate) fn release_stream_pending(
        &mut self,
        waiters_out: &mut Vec<Waker>,
    ) -> (usize, Option<WakeCallback>) {
        self.debug_assert_stream_pending_count();
        let mut released = 0usize;
        let mut wake = None;
        if self.stream_pending_count == 0 {
            return (released, wake);
        }
        for idx in 0..self.metas.len() {
            if !self.metas[idx].is_free()
                && self.clear_stream_pending(idx, FLAG_IS_FETCHING)
            {
                waiters_out.append(&mut self.payloads[idx].in_flight_waiters);
                wake = self.mark_dirty(QuerySlotId(idx as u32));
                released += 1;
            }
        }
        (released, wake)
    }

    /// Wildcard `*` invalidation: bumps `wildcard_epoch` (implicitly invalidating every slot,
    /// including inactive ones), invalidates every active slot into `active_out`, and releases
    /// every (also inactive) `StreamPending` slot so no waiter blocks on a stream chunk the
    /// client now refuses. Returns whether any slot was invalidated or released.
    pub(crate) fn invalidate_all_slots(
        &mut self,
        now_i64: i64,
        mut active_out: Option<&mut Vec<QueryHandle>>,
        waiters_out: &mut Vec<Waker>,
    ) -> bool {
        self.wildcard_epoch = self.wildcard_epoch.wrapping_add(1);
        self.wildcard_invalidated_at_ms = self.wildcard_invalidated_at_ms.max(now_i64);
        let active_len = self.active_slots.len();
        for i in 0..active_len {
            let slot = self.active_slots[i];
            self.invalidate_slot(slot, now_i64, active_out.as_deref_mut(), waiters_out);
        }
        let (released, _) = self.release_stream_pending(waiters_out);
        active_len > 0 || released > 0
    }

    #[inline]
    pub(crate) fn debug_assert_stream_pending_count(&self) {
        debug_assert_eq!(
            self.stream_pending_count,
            self.metas
                .iter()
                .filter(|m| !m.is_free() && m.is_stream_pending())
                .count(),
            "stream_pending_count drifted from FLAG_STREAM_PENDING"
        );
    }

    pub(crate) fn mark_dirty(&mut self, slot: QuerySlotId) -> Option<WakeCallback> {
        let meta = &mut self.metas[slot.index()];
        meta.data_version = meta.data_version.wrapping_add(1).max(1);
        if (meta.flags & FLAG_IN_DIRTY_QUEUE) == 0 {
            meta.flags |= FLAG_IN_DIRTY_QUEUE;
            self.dirty_slots.push(slot);
        }
        self.wake_cb.clone()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn insert_slot(
        &mut self,
        proc_id: ProcId,
        proc_name: &'static str,
        key_hash: u64,
        encoded_args: Bytes,
        options: QueryOptions,
        tags: &[Tag64],
        overflow_all: bool,
        now_ms: u64,
    ) -> QueryHandle {
        let (slot, slot_gen) = if let Some(reused) = self.free_slots.pop() {
            let next_gen = self.metas[reused.index()].slot_gen.wrapping_add(1).max(1);
            (reused, next_gen)
        } else {
            let idx = u32::try_from(self.metas.len()).expect("query cache exceeded u32::MAX slots");
            self.metas.push(QueryMeta::free(1));
            self.payloads.push(QueryPayload::empty());
            (QuerySlotId(idx), 1)
        };

        let old_head = self.key_index.get(&key_hash).copied().unwrap_or(NONE_IDX);
        // Preserve `FLAG_IN_DIRTY_QUEUE` across evict+reuse so `dirty_slots.len() <= metas.len()`.
        let mut flags = self.metas[slot.index()].flags & FLAG_IN_DIRTY_QUEUE;
        if options.refetch_on_focus {
            flags |= FLAG_REFETCH_ON_FOCUS;
        }
        if options.refetch_on_reconnect {
            flags |= FLAG_REFETCH_ON_RECONNECT;
        }
        if overflow_all {
            flags |= FLAG_SUBSCRIBED_ALL;
            self.subscribed_all_count += 1;
        }

        let mut first_tag_edge = NONE_IDX;
        if !overflow_all && !tags.is_empty() {
            self.tags.attach_tags(slot, &mut first_tag_edge, tags);
        }

        self.metas[slot.index()] = QueryMeta {
            proc_id,
            args_hash: key_hash,
            updated_at_ms: i64::try_from(now_ms).unwrap_or(i64::MAX),
            invalidated_epoch: self.wildcard_epoch,
            stale_time_ms: options.stale_time_ms,
            gc_time_ms: options.gc_time_ms,
            fetch_gen: 1,
            data_version: 1,
            slot_gen,
            hash_next: old_head,
            first_tag_edge,
            subscriber_count: 0,
            flags,
            optimistic_rev: 0,
        };
        let payload = &mut self.payloads[slot.index()];
        let _ = payload.reset();
        payload.proc_name = proc_name;
        payload.encoded_args = encoded_args;
        payload.last_inactive_ms = now_ms;
        payload.options = options;

        self.key_index.insert(key_hash, slot.raw());
        self.live_count += 1;

        QueryHandle {
            slot,
            generation: slot_gen,
        }
    }

    pub(crate) fn evict_slot(&mut self, slot: QuerySlotId, waiters_out: &mut Vec<Waker>) {
        let idx = slot.index();
        if self.metas[idx].is_free() || self.metas[idx].subscriber_count > 0 {
            return;
        }
        if (self.metas[idx].flags & FLAG_SUBSCRIBED_ALL) != 0 {
            self.subscribed_all_count = self.subscribed_all_count.saturating_sub(1);
        }
        self.clear_stream_pending(idx, 0);

        let key_hash = self.metas[idx].args_hash;
        let next_in_chain = self.metas[idx].hash_next;

        if let Some(&head) = self.key_index.get(&key_hash) {
            if head == slot.raw() {
                if next_in_chain == NONE_IDX {
                    self.key_index.remove(&key_hash);
                } else {
                    self.key_index.insert(key_hash, next_in_chain);
                }
            } else {
                let mut cur = head;
                while cur != NONE_IDX {
                    let cur_next = self.metas[cur as usize].hash_next;
                    if cur_next == slot.raw() {
                        self.metas[cur as usize].hash_next = next_in_chain;
                        break;
                    }
                    cur = cur_next;
                }
            }
        }

        let mut first_edge = self.metas[idx].first_tag_edge;
        self.tags.unlink_slot(&mut first_edge);
        waiters_out.extend(self.payloads[idx].reset());

        let dirty_bit = self.metas[idx].flags & FLAG_IN_DIRTY_QUEUE;
        let next_gen = self.metas[idx].slot_gen.wrapping_add(1).max(1);
        let mut free_meta = QueryMeta::free(next_gen);
        free_meta.flags |= dirty_bit;
        self.metas[idx] = free_meta;
        self.free_slots.push(slot);
        self.live_count = self.live_count.saturating_sub(1);
    }

    /// Invalidates every live slot carrying any tag in `tags` (plus wildcard-subscribed slots)
    /// into optional `active_out`, returning how many slot visits occurred.
    pub(crate) fn invalidate_tags_locked(
        &mut self,
        tags: &[Tag64],
        now_i64: i64,
        mut active_out: Option<&mut Vec<QueryHandle>>,
        waiters_out: &mut Vec<Waker>,
    ) -> usize {
        let mut visited_count = 0usize;
        for &tag in tags {
            let mut cur_slots = [QuerySlotId(0); 32];
            let mut len = 0usize;
            let mut overflow: Option<Vec<QuerySlotId>> = None;
            self.tags.for_each_slot(tag, |slot| {
                if let Some(vec) = &mut overflow {
                    vec.push(slot);
                } else if len < cur_slots.len() {
                    cur_slots[len] = slot;
                    len += 1;
                } else {
                    let mut vec = Vec::with_capacity(64);
                    vec.extend_from_slice(&cur_slots);
                    vec.push(slot);
                    overflow = Some(vec);
                }
            });
            if let Some(vec) = overflow {
                for slot in vec {
                    self.invalidate_slot(slot, now_i64, active_out.as_deref_mut(), waiters_out);
                    visited_count += 1;
                }
            } else {
                for &slot in &cur_slots[..len] {
                    self.invalidate_slot(slot, now_i64, active_out.as_deref_mut(), waiters_out);
                    visited_count += 1;
                }
            }
        }
        if !tags.is_empty() && self.subscribed_all_count > 0 {
            for idx in 0..self.metas.len() {
                if !self.metas[idx].is_free()
                    && (self.metas[idx].flags & FLAG_SUBSCRIBED_ALL) != 0
                {
                    self.invalidate_slot(
                        QuerySlotId(idx as u32),
                        now_i64,
                        active_out.as_deref_mut(),
                        waiters_out,
                    );
                    visited_count += 1;
                }
            }
        }
        visited_count
    }

    pub(crate) fn invalidate_slot(
        &mut self,
        slot: QuerySlotId,
        now_i64: i64,
        active_out: Option<&mut Vec<QueryHandle>>,
        waiters_out: &mut Vec<Waker>,
    ) {
        let idx = slot.index();
        if self.metas[idx].is_free() {
            return;
        }
        self.clear_stream_pending(idx, FLAG_IS_FETCHING | FLAG_HYDRATED);
        let meta = &mut self.metas[idx];
        meta.fetch_gen = meta.fetch_gen.wrapping_add(1).max(1);
        meta.flags |= FLAG_IS_INVALIDATED;
        let generation = meta.slot_gen;
        let sub_count = meta.subscriber_count;
        let payload = &mut self.payloads[idx];
        let is_refetch_active = sub_count > 0 && payload.enabled_subscribers > 0;
        payload.invalidated_at_ms = payload.invalidated_at_ms.max(now_i64);
        waiters_out.append(&mut payload.in_flight_waiters);
        let _ = self.mark_dirty(slot);
        if is_refetch_active && let Some(out) = active_out {
            let handle = QueryHandle { slot, generation };
            if !out.contains(&handle) {
                out.push(handle);
            }
        }
    }

    pub(crate) fn gc_sweep(
        &mut self,
        now_ms: u64,
        max_steps: usize,
        max_entries: usize,
        waiters_out: &mut Vec<Waker>,
    ) -> usize {
        if self.metas.is_empty() {
            return 0;
        }
        let mut evicted = 0usize;
        let steps = max_steps.min(self.metas.len());
        for _ in 0..steps {
            if self.gc_cursor >= self.metas.len() {
                self.gc_cursor = 0;
            }
            let idx = self.gc_cursor;
            self.gc_cursor += 1;

            let meta = self.metas[idx];
            if meta.is_free() || meta.subscriber_count > 0 {
                continue;
            }
            let inactive_for = now_ms.saturating_sub(self.payloads[idx].last_inactive_ms);
            if inactive_for >= u64::from(meta.gc_time_ms) {
                self.evict_slot(QuerySlotId(idx as u32), waiters_out);
                evicted += 1;
            }
        }

        while self.live_count > max_entries {
            let mut oldest: Option<(QuerySlotId, u64)> = None;
            for (idx, meta) in self.metas.iter().enumerate() {
                if meta.is_free() || meta.subscriber_count > 0 {
                    continue;
                }
                let ts = self.payloads[idx].last_inactive_ms;
                if oldest.is_none_or(|(_, best_ts)| ts < best_ts) {
                    oldest = Some((QuerySlotId(idx as u32), ts));
                }
            }
            match oldest {
                Some((slot, _)) => {
                    self.evict_slot(slot, waiters_out);
                    evicted += 1;
                }
                None => break,
            }
        }
        evicted
    }
}
