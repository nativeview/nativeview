//! O(k) tag invalidation, O(1) wildcard invalidation, focus/reconnect refetch queries,
//! bounded GC sweep, and cache diagnostics on [`QueryClient`].

use core::sync::atomic::Ordering;
use std::collections::HashMap;

use nativeview_rpc::Tag64;

use crate::engine::{run_side_effects, QueryClient};
use crate::slab::{
    DeferredDrops, QuerySlotId, FLAG_HAS_DATA, FLAG_HAS_ERROR, FLAG_HYDRATED, FLAG_IN_DIRTY_QUEUE,
    FLAG_IS_FETCHING, FLAG_IS_INVALIDATED, FLAG_REFETCH_ON_FOCUS, FLAG_REFETCH_ON_RECONNECT,
};
use crate::state::{CacheState, RemoteClearCallback, WakeCallback};
use crate::sync::SyncMessageRef;
use crate::types::{IdentityBuildHasher, QueryHandle, QueryOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClearOrigin {
    LocalBroadcast,
    LocalSilent,
    RemoteSync,
}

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

/// Applies per-subscriber options and updates the exact `enabled_subscribers` refcount when an
/// observer attaches to an existing slot (shared by typed `subscribe` and Direct-FFI `subscribe_raw`).
pub(crate) fn apply_subscribe_options(
    s: &mut CacheState,
    slot: QuerySlotId,
    options: QueryOptions,
) {
    let idx = slot.index();
    let meta = &mut s.metas[idx];
    if meta.subscriber_count == 0 {
        meta.stale_time_ms = options.stale_time_ms;
        meta.gc_time_ms = options.gc_time_ms;
        if options.refetch_on_focus {
            meta.flags |= FLAG_REFETCH_ON_FOCUS;
        } else {
            meta.flags &= !FLAG_REFETCH_ON_FOCUS;
        }
        if options.refetch_on_reconnect {
            meta.flags |= FLAG_REFETCH_ON_RECONNECT;
        } else {
            meta.flags &= !FLAG_REFETCH_ON_RECONNECT;
        }
        s.payloads[idx].options = options;
        s.payloads[idx].enabled_subscribers = u32::from(options.enabled);
    } else {
        meta.stale_time_ms = meta.stale_time_ms.min(options.stale_time_ms);
        meta.gc_time_ms = meta.gc_time_ms.max(options.gc_time_ms);
        if options.refetch_on_focus {
            meta.flags |= FLAG_REFETCH_ON_FOCUS;
        }
        if options.refetch_on_reconnect {
            meta.flags |= FLAG_REFETCH_ON_RECONNECT;
        }
        if options.enabled {
            s.payloads[idx].enabled_subscribers =
                s.payloads[idx].enabled_subscribers.saturating_add(1);
        }
        s.payloads[idx].options.enabled = s.payloads[idx].enabled_subscribers > 0;
    }
}

impl<T, C> QueryClient<T, C> {
    /// Invalidates all queries tagged with any tag in `tags` (O(k) via flat `TagEdge` pool) into
    /// caller-reused scratch buffer `active_out` (zero heap allocations when `active_out` is
    /// pre-sized and each tag links `<= 32` slots; larger fan-outs spill cleanly to a temporary
    /// heap buffer).
    pub fn invalidate_tags_into(&self, tags: &[Tag64], active_out: &mut Vec<QueryHandle>) {
        active_out.clear();
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (wake, waiters, sync_cb) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let visited_count =
                s.invalidate_tags_locked(tags, now_i64, Some(active_out), &mut waiters);
            let wake = if visited_count > 0 {
                s.wake_cb.clone()
            } else {
                None
            };
            let sync_cb = if !tags.is_empty() {
                s.sync_cb.clone()
            } else {
                None
            };
            (wake, waiters, sync_cb)
        });
        run_side_effects(wake, waiters);
        if let Some(cb) = sync_cb {
            cb(now_i64, SyncMessageRef::InvalidateTags(tags));
        }
    }

    /// Invalidates all queries tagged with any tag in `tags`, returning active mounted handles
    /// that should refetch.
    pub fn invalidate_tags(&self, tags: &[Tag64]) -> Vec<QueryHandle> {
        let mut active = Vec::new();
        self.invalidate_tags_into(tags, &mut active);
        active
    }

    /// O(active) wildcard `*` invalidation (`wildcard_epoch += 1`), marking active mounted queries
    /// dirty and returning their handles for refetch. Any in-flight fetches started on earlier
    /// epochs are rejected automatically on completion even on inactive slots, and every
    /// (also inactive) `StreamPending` slot is released so no waiter blocks on a stream chunk the
    /// client will now refuse.
    pub fn invalidate_all(&self) -> Vec<QueryHandle> {
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (active, wake, waiters, sync_cb) = self.inner.state.with(|s| {
            let mut out = Vec::with_capacity(s.active_slots.len());
            let mut waiters = Vec::new();
            s.invalidate_all_slots(now_i64, Some(&mut out), &mut waiters);
            (out, s.wake_cb.clone(), waiters, s.sync_cb.clone())
        });
        run_side_effects(wake, waiters);
        if let Some(cb) = sync_cb {
            cb(now_i64, SyncMessageRef::InvalidateAll);
        }
        active
    }

    /// Monotonic counter incremented on every [`Self::clear`] call. Reactive UI bridges observe
    /// this lock-free atomic epoch to cancel pre-clear fetch tasks and drop hook-local state
    /// (such as `keep_previous_data` placeholders and infinite page windows).
    #[inline]
    pub fn clear_epoch(&self) -> u64 {
        self.inner.clear_epoch.load(Ordering::Acquire)
    }

    /// Drops every cached entry across the client before anything renders: evicts every inactive
    /// slot (`subscriber_count == 0`), wipes all cached data, errors, raw bytes, optimistic
    /// overlays, and in-flight state from active slots (`subscriber_count > 0`), bumps the
    /// wildcard epoch and per-slot fetch generations so any pre-clear in-flight responses are
    /// rejected on completion, wakes waiting observers, and broadcasts `ClearAll` to attached
    /// multi-tab sync peers so peer tabs wipe their caches identically.
    ///
    /// Unlike [`Self::invalidate_all`], which leaves stale data visible until refetches land,
    /// `clear` guarantees zero subsequent [`Self::read`] snapshots carry pre-clear data—making it
    /// safe for account sign-out or user-switch boundaries. If your app also maintains an
    /// [`crate::EntityCache`] or [`crate::MutationQueue`], call [`crate::EntityCache::clear`] and
    /// [`crate::MutationQueue::clear`] (or [`crate::MutationQueue::clear_persisted`]) alongside
    /// this method.
    pub fn clear(&self) {
        self.clear_inner(ClearOrigin::LocalBroadcast);
    }

    /// Like [`Self::clear`], but wipes ONLY this client's local cache without broadcasting
    /// `ClearAll` to attached multi-tab sync peers and without invoking the remote-clear callback.
    pub fn clear_local(&self) {
        self.clear_inner(ClearOrigin::LocalSilent);
    }

    /// Returns the most recent [`Self::clear_epoch`] triggered by a remote multi-tab `ClearAll`
    /// sync message (`0` if no remote `ClearAll` has been applied on this client).
    #[inline]
    pub fn remote_clear_epoch(&self) -> u64 {
        self.inner.state.with(|s| s.remote_clear_epoch)
    }

    /// Atomically snapshots `(clear_epoch, remote_clear_epoch)` under a single cache lock
    /// acquisition so bridges never observe a split between local/remote clear epochs.
    #[inline]
    pub fn clear_epochs(&self) -> (u64, u64) {
        self.inner.state.with(|s| {
            (
                self.inner.clear_epoch.load(Ordering::Acquire),
                s.remote_clear_epoch,
            )
        })
    }

    /// Atomically snapshots `(clear_epoch, remote_clear_epoch)` and drains dirty slots ONLY when
    /// `remote_clear_epoch <= handled_remote_epoch`. When a newer remote `ClearAll` is pending,
    /// leaves `dirty_slots` untouched so bridges can clear `EntityStore`, detach realtime, and run
    /// `on_remote_clear` strictly before notifying reactive query slots.
    pub fn drain_dirty_slots_unless_remote_clear(
        &self,
        handled_remote_epoch: u64,
        out: &mut Vec<(QuerySlotId, u32)>,
    ) -> (u64, u64) {
        out.clear();
        self.inner.state.with(|s| {
            let cur_clear = self.inner.clear_epoch.load(Ordering::Acquire);
            let remote_clear = s.remote_clear_epoch;
            if remote_clear > handled_remote_epoch {
                return (cur_clear, remote_clear);
            }
            for slot in s.dirty_slots.drain(..) {
                let meta = &mut s.metas[slot.index()];
                meta.flags &= !FLAG_IN_DIRTY_QUEUE;
                if !meta.is_free() {
                    out.push((slot, meta.data_version));
                }
            }
            (cur_clear, remote_clear)
        })
    }

    /// Registers a callback invoked strictly outside the cache lock whenever a remote multi-tab
    /// sync peer delivers `ClearAll`, receiving the newly advanced [`Self::clear_epoch`].
    ///
    /// Never fires for local [`Self::clear`] or [`Self::clear_local`] calls. Returns a monotonic
    /// token for [`Self::clear_remote_clear_callback`].
    pub fn set_remote_clear_callback(&self, cb: RemoteClearCallback) -> u64 {
        let (token, old) = self.inner.state.with(|s| {
            s.remote_clear_cb_id = s.remote_clear_cb_id.wrapping_add(1).max(1);
            let old = s.remote_clear_cb.replace(cb);
            (s.remote_clear_cb_id, old)
        });
        drop(old);
        token
    }

    /// Detaches the remote-clear callback registered under `token` (no-op if another callback has
    /// since replaced it).
    pub fn clear_remote_clear_callback(&self, token: u64) {
        let old = self.inner.state.with(|s| {
            if s.remote_clear_cb_id == token {
                s.remote_clear_cb.take()
            } else {
                None
            }
        });
        drop(old);
    }

    pub(crate) fn clear_inner(&self, origin: ClearOrigin) {
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (new_epoch, drops, wake, waiters, sync_cb, remote_clear_cb) =
            self.inner.state.with(|s| {
                s.wildcard_epoch = s.wildcard_epoch.wrapping_add(1);
                s.wildcard_invalidated_at_ms = s.wildcard_invalidated_at_ms.max(now_i64);
                let mut waiters = Vec::new();
                let mut drops = DeferredDrops::default();
                for idx in 0..s.metas.len() {
                    if s.metas[idx].is_free() {
                        continue;
                    }
                    let slot = QuerySlotId(idx as u32);
                    if s.metas[idx].subscriber_count == 0 {
                        s.evict_slot(slot, &mut waiters, &mut drops);
                    } else {
                        let payload = &mut s.payloads[idx];
                        drops.push_value(payload.committed.take());
                        drops.push_value(payload.committed_error.take());
                        drops.push_value(payload.effective_optimistic.take());
                        drops.layers.append(&mut payload.optimistic_layers);
                        s.clear_stream_pending(
                            idx,
                            FLAG_HAS_DATA
                                | FLAG_HAS_ERROR
                                | FLAG_HYDRATED
                                | FLAG_IS_INVALIDATED
                                | FLAG_IS_FETCHING,
                        );
                        let meta = &mut s.metas[idx];
                        meta.fetch_gen = meta.fetch_gen.wrapping_add(1).max(1);
                        meta.optimistic_rev = meta.optimistic_rev.wrapping_add(1);
                        meta.updated_at_ms = 0;
                        meta.invalidated_epoch = s.wildcard_epoch;

                        let payload = &mut s.payloads[idx];
                        payload.bump_committed_rev();
                        payload.invalidated_at_ms = payload.invalidated_at_ms.max(now_i64);
                        waiters.append(&mut payload.in_flight_waiters);
                        payload.raw_response = None;
                        payload.raw_body_hash = 0;
                        payload.raw_error = None;
                        payload.completed_seq = 0;
                        payload.completed_invalidation_version = 0;
                        let _ = s.mark_dirty(slot);
                    }
                }
                let new_epoch = self
                    .inner
                    .clear_epoch
                    .fetch_add(1, Ordering::AcqRel)
                    .wrapping_add(1);
                if origin == ClearOrigin::RemoteSync {
                    s.remote_clear_epoch = new_epoch;
                }
                let sync_cb = (origin == ClearOrigin::LocalBroadcast)
                    .then(|| s.sync_cb.clone())
                    .flatten();
                let remote_clear_cb = (origin == ClearOrigin::RemoteSync)
                    .then(|| s.remote_clear_cb.clone())
                    .flatten();
                (
                    new_epoch,
                    drops,
                    s.wake_cb.clone(),
                    waiters,
                    sync_cb,
                    remote_clear_cb,
                )
            });
        drop(drops);
        if let Some(cb) = remote_clear_cb {
            cb(new_epoch);
        }
        run_side_effects(wake, waiters);
        if let Some(cb) = sync_cb {
            cb(now_i64, SyncMessageRef::ClearAll);
        }
    }

    /// Unsubscribes one observer from `handle`, updating the slot's exact `enabled_subscribers`
    /// refcount according to `was_enabled` so mixed enabled/disabled subscribers sharing one slot
    /// never leave a stale enabled state behind.
    pub fn unsubscribe_with_enabled(&self, handle: QueryHandle, was_enabled: bool) {
        let now_ms = self.inner.clock.now_ms();
        let tag_cb = self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return None;
            }
            let idx = handle.slot.index();
            if was_enabled {
                s.payloads[idx].enabled_subscribers =
                    s.payloads[idx].enabled_subscribers.saturating_sub(1);
            }
            let changed = s.deactivate_slot(handle.slot, now_ms);
            let remaining = s.metas[idx].subscriber_count;
            s.payloads[idx].enabled_subscribers =
                s.payloads[idx].enabled_subscribers.min(remaining);
            if remaining > 0 {
                s.payloads[idx].options.enabled = s.payloads[idx].enabled_subscribers > 0;
            }
            changed.then(|| s.tag_interest_cb.clone()).flatten()
        });
        if let Some(cb) = tag_cb {
            cb();
        }
    }

    /// Adjusts the slot's exact `enabled_subscribers` refcount for an observer transitioning from
    /// `was_enabled` to `now_enabled` (idempotent no-op when `was_enabled == now_enabled`),
    /// preventing accidental double-increment or double-decrement by construction.
    pub fn adjust_slot_enabled(&self, handle: QueryHandle, was_enabled: bool, now_enabled: bool) {
        if was_enabled == now_enabled {
            return;
        }
        self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return;
            }
            let idx = handle.slot.index();
            let subs = s.metas[idx].subscriber_count;
            if now_enabled {
                s.payloads[idx].enabled_subscribers = s.payloads[idx]
                    .enabled_subscribers
                    .saturating_add(1)
                    .min(subs);
            } else {
                s.payloads[idx].enabled_subscribers =
                    s.payloads[idx].enabled_subscribers.saturating_sub(1);
            }
            s.payloads[idx].options.enabled = s.payloads[idx].is_enabled(subs);
        });
    }

    /// Returns `true` when `handle` is live and currently enabled (`enabled_subscribers > 0` for
    /// active slots, or `options.enabled` for inactive slots).
    #[inline]
    pub fn is_slot_enabled(&self, handle: QueryHandle) -> bool {
        self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return false;
            }
            let idx = handle.slot.index();
            s.payloads[idx].is_enabled(s.metas[idx].subscriber_count)
        })
    }

    /// Marks explicit live `handles` invalidated and dirty (bumping `fetch_gen` and waking the
    /// registered UI observer once), e.g. for handles returned by [`Self::on_window_focus`] or
    /// [`Self::on_network_online`].
    pub fn invalidate_handles(&self, handles: &[QueryHandle]) {
        if handles.is_empty() {
            return;
        }
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (wake, waiters) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let mut touched = false;
            for &handle in handles {
                if s.is_live(handle) {
                    s.invalidate_slot(handle.slot, now_i64, None, &mut waiters);
                    touched = true;
                }
            }
            let wake = if touched { s.wake_cb.clone() } else { None };
            (wake, waiters)
        });
        run_side_effects(wake, waiters);
    }

    /// Returns active mounted stale/errored handles eligible for refetch on window focus.
    pub fn on_window_focus(&self) -> Vec<QueryHandle> {
        self.collect_refetch_eligible(FLAG_REFETCH_ON_FOCUS)
    }

    /// Returns active mounted stale/errored handles eligible for refetch on network reconnect.
    pub fn on_network_online(&self) -> Vec<QueryHandle> {
        self.collect_refetch_eligible(FLAG_REFETCH_ON_RECONNECT)
    }

    fn collect_refetch_eligible(&self, required_flag: u16) -> Vec<QueryHandle> {
        let now_ms = self.inner.clock.now_ms();
        let grace = self.inner.config.hydration_grace_ms;
        self.inner.state.with(|s| {
            let mut out = Vec::new();
            for &slot in &s.active_slots {
                let idx = slot.index();
                let meta = s.metas[idx];
                if s.payloads[idx].is_enabled(meta.subscriber_count)
                    && (meta.flags & required_flag) != 0
                    && !meta.is_fetching()
                    && (meta.has_error() || meta.is_stale(now_ms, s.wildcard_epoch, grace))
                {
                    out.push(QueryHandle {
                        slot,
                        generation: meta.slot_gen,
                    });
                }
            }
            out
        })
    }

    /// Runs a bounded incremental GC sweep over up to `max_steps` slots, returning how many
    /// expired inactive slots were evicted (waking waiters and dropping evicted payloads strictly
    /// outside the lock).
    pub fn gc_sweep(&self, max_steps: usize) -> usize {
        let now_ms = self.inner.clock.now_ms();
        let (evicted, waiters, drops) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let mut drops = DeferredDrops::default();
            let evicted = s.gc_sweep(
                now_ms,
                max_steps,
                self.inner.config.max_entries,
                &mut waiters,
                &mut drops,
            );
            (evicted, waiters, drops)
        });
        drop(drops);
        run_side_effects(None, waiters);
        evicted
    }

    /// Returns the total number of live (occupied) cache slots.
    #[inline]
    pub fn live_slot_count(&self) -> usize {
        self.inner.state.with(|s| s.live_count)
    }

    /// Returns the number of currently active (mounted) cache slots with `subscriber_count > 0`.
    #[inline]
    pub fn active_slot_count(&self) -> usize {
        self.inner.state.with(|s| s.active_slots.len())
    }

    /// Returns the number of live `(Tag64, QuerySlotId)` edges in the inverted tag index.
    #[inline]
    pub fn tag_edge_count(&self) -> usize {
        self.inner.state.with(|s| s.tags.live_edge_count())
    }

    /// Registers a callback invoked strictly outside the cache lock whenever any active tag's
    /// reference count transitions `0 -> 1` or `1 -> 0` (or active wildcard interest toggles),
    /// returning a monotonic token for [`Self::clear_tag_interest_callback`].
    pub fn set_tag_interest_callback(&self, cb: WakeCallback) -> u64 {
        let (token, old) = self.inner.state.with(|s| {
            s.tag_interest_cb_id = s.tag_interest_cb_id.wrapping_add(1).max(1);
            let old = s.tag_interest_cb.replace(cb);
            (s.tag_interest_cb_id, old)
        });
        drop(old);
        token
    }

    /// Detaches the tag-interest callback registered under `token` (no-op if another callback has
    /// since replaced it).
    pub fn clear_tag_interest_callback(&self, token: u64) {
        let old = self.inner.state.with(|s| {
            if s.tag_interest_cb_id == token {
                s.tag_interest_cb.take()
            } else {
                None
            }
        });
        drop(old);
    }

    /// Returns `true` if any active (mounted) query slot currently requires wildcard subscription.
    #[inline]
    pub fn has_active_subscribed_all(&self) -> bool {
        self.inner.state.with(|s| s.active_tags.has_subscribed_all())
    }

    /// Returns the number of distinct active (mounted) [`Tag64`] subscriptions currently tracked
    /// in O(1).
    #[inline]
    pub fn active_tag_count(&self) -> usize {
        self.inner.state.with(|s| s.active_tags.active_len())
    }

    /// Copies every currently active (mounted) [`Tag64`] into `out` (zero heap allocations when
    /// `out` has capacity). Returns `true` if any active slot requires wildcard subscription
    /// (`FLAG_SUBSCRIBED_ALL`).
    pub fn snapshot_active_tags_into(&self, out: &mut Vec<Tag64>) -> bool {
        self.inner.state.with(|s| s.active_tags.snapshot_into(out))
    }

    /// Drains coalesced `0 -> 1` (`added`) and `1 -> 0` (`removed`) active tag transitions since
    /// the last drain (zero heap allocations when `added` and `removed` have capacity).
    pub fn drain_tag_deltas(&self, added: &mut Vec<Tag64>, removed: &mut Vec<Tag64>) {
        self.inner
            .state
            .with(|s| s.active_tags.drain_deltas(added, removed));
    }
}
