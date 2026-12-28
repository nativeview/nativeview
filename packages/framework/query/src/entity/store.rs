//! Thread-safe (`Arc<Mutex>` native / `Rc<RefCell>` `wasm32`) unified [`EntityStore`] combining
//! [`EntityCache`], [`MutationQueue`], lock-free typed optimistic patch folding, UI/outbox wake
//! callbacks, and atomic `clear_epoch` guards.

use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::BTreeSet;

use crate::engine::CacheLock;
use crate::outbox::MutationQueue;
use crate::state::WakeCallback;
#[cfg(not(target_arch = "wasm32"))]
use crate::types::SystemClock;
use crate::types::{Clock, MutationId, Shared};

use super::table::{
    fold_entity_recompute_job, EntityDirtyBatch, EntityRecomputeJob, TableChangeCallback,
    TableSubId,
};
use super::tx::{EntityOptimisticHandle, EntityOptimisticTx};
use super::types::{
    next_mutation_id, EntityChangeCallback, EntityRow, EntitySubId, RealtimeRowPatch,
    SnapshotStamp, TableSnapshotBatch,
};
use super::value::{Entity, EntityId, EntityRecord, RecordKey, TEMP_ID_PREFIX};
use super::{EntityCache, PendingNotifications};

pub(super) struct EntityStoreState {
    pub(super) cache: EntityCache,
    pub(super) outbox: MutationQueue,
    pub(super) wake_cb: Option<WakeCallback>,
    pub(super) wake_cb_id: u64,
    pub(super) outbox_wake_cb: Option<WakeCallback>,
    pub(super) outbox_wake_cb_id: u64,
}

pub(super) struct EntityStoreInner {
    pub(super) clock: Shared<dyn Clock>,
    pub(super) clear_epoch: AtomicU64,
    pub(super) state: CacheLock<EntityStoreState>,
}

/// Cloneable, thread-safe (native) / single-threaded (`wasm32`) normalized entity and outbox store.
///
/// The interior lock is NEVER held across user patch closures, subscriber notifications, wake
/// callbacks, or `.await` points.
#[derive(Clone)]
pub struct EntityStore {
    pub(super) inner: Shared<EntityStoreInner>,
}

impl PartialEq for EntityStore {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for EntityStore {}

impl core::fmt::Debug for EntityStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.inner.state.with(|s| {
            f.debug_struct("EntityStore")
                .field("clear_epoch", &self.clear_epoch())
                .field("cache", &s.cache)
                .field("outbox_len", &s.outbox.len())
                .finish()
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for EntityStore {
    fn default() -> Self {
        Self::new()
    }
}

impl EntityStore {
    /// Creates an empty [`EntityStore`] backed by [`SystemClock::new`] and [`MutationQueue::new`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Self {
        Self::with_clock(Shared::new(SystemClock::new()))
    }

    /// Creates an empty [`EntityStore`] with an explicit [`Clock`] (required on `wasm32`).
    pub fn with_clock(clock: Shared<dyn Clock>) -> Self {
        Self::with_outbox(clock, MutationQueue::new())
    }

    /// Creates an [`EntityStore`] with an explicit [`Clock`] and pre-configured [`MutationQueue`].
    pub fn with_outbox(clock: Shared<dyn Clock>, outbox: MutationQueue) -> Self {
        Self {
            inner: Shared::new(EntityStoreInner {
                clock,
                clear_epoch: AtomicU64::new(0),
                state: CacheLock::new(EntityStoreState {
                    cache: EntityCache::new_deferred(),
                    outbox,
                    wake_cb: None,
                    wake_cb_id: 0,
                    outbox_wake_cb: None,
                    outbox_wake_cb_id: 0,
                }),
            }),
        }
    }

    /// Returns the monotonic epoch incremented on every [`Self::clear`].
    #[inline]
    pub fn clear_epoch(&self) -> u64 {
        self.inner.clear_epoch.load(Ordering::Acquire)
    }

    /// Reads the current monotonic timestamp in milliseconds from this store's [`Clock`].
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.inner.clock.now_ms()
    }

    /// Registers a UI wake callback invoked outside the lock whenever records, tables, or `tmp:`
    /// promotions become dirty, returning a monotonic token for [`Self::clear_wake_callback`].
    pub fn set_wake_callback(&self, cb: WakeCallback) -> u64 {
        self.inner.state.with(|s| {
            s.wake_cb_id = s.wake_cb_id.wrapping_add(1).max(1);
            s.wake_cb = Some(cb);
            s.wake_cb_id
        })
    }

    /// Detaches the UI wake callback registered under `token`.
    pub fn clear_wake_callback(&self, token: u64) {
        self.inner.state.with(|s| {
            if s.wake_cb_id == token {
                s.wake_cb = None;
            }
        });
    }

    /// Registers an outbox wake callback invoked outside the lock whenever outbox dispatchability
    /// changes (enqueue, retry, offline->online, commit, clear, adopt), returning a token for
    /// [`Self::clear_outbox_wake_callback`].
    pub fn set_outbox_wake_callback(&self, cb: WakeCallback) -> u64 {
        self.inner.state.with(|s| {
            s.outbox_wake_cb_id = s.outbox_wake_cb_id.wrapping_add(1).max(1);
            s.outbox_wake_cb = Some(cb);
            s.outbox_wake_cb_id
        })
    }

    /// Detaches the outbox wake callback registered under `token`.
    pub fn clear_outbox_wake_callback(&self, token: u64) {
        self.inner.state.with(|s| {
            if s.outbox_wake_cb_id == token {
                s.outbox_wake_cb = None;
            }
        });
    }

    /// Drops every entity table, watermark, overlay, and queued outbox mutation, increments
    /// [`Self::clear_epoch`], and wakes UI, outbox, and active subscribers strictly outside the
    /// lock (safe for account sign-out / user switch).
    pub fn clear(&self) {
        let (notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            s.outbox.clear(&mut s.cache);
            s.cache.clear();
            self.inner.clear_epoch.fetch_add(1, Ordering::Release);
            (
                s.cache.take_deferred_notifications(),
                s.wake_cb.clone(),
                s.outbox_wake_cb.clone(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
    }

    /// Drains coalesced dirty records, tables, and `tmp:` promotions into `out` (zero heap
    /// allocations in steady state when reusing `out`).
    pub fn drain_dirty(&self, out: &mut EntityDirtyBatch) {
        self.inner.state.with(|s| s.cache.drain_dirty(out));
    }

    /// Subscribes to `key` with an optional change callback, returning a stable [`EntitySubId`].
    pub fn subscribe_record(
        &self,
        key: RecordKey,
        on_change: Option<EntityChangeCallback>,
    ) -> EntitySubId {
        self.inner
            .state
            .with(|s| s.cache.subscribe_record(key, on_change))
    }

    /// Unsubscribes record subscription `sub_id`.
    pub fn unsubscribe_record(&self, sub_id: EntitySubId) -> bool {
        self.inner
            .state
            .with(|s| s.cache.unsubscribe_record(sub_id))
    }

    /// Subscribes to all changes in `table`, returning a stable [`TableSubId`].
    pub fn subscribe_table(
        &self,
        table: impl Into<String>,
        on_change: Option<TableChangeCallback>,
    ) -> TableSubId {
        self.inner
            .state
            .with(|s| s.cache.subscribe_table(table, on_change))
    }

    /// Unsubscribes table subscription `sub_id`.
    pub fn unsubscribe_table(&self, sub_id: TableSubId) -> bool {
        self.inner
            .state
            .with(|s| s.cache.unsubscribe_table(sub_id))
    }

    /// Zero-allocation warm read of a typed [`Entity`] in `E::TABLE` (automatically resolves
    /// rewritten `tmp:` IDs without allocating).
    #[inline]
    pub fn get<E: Entity>(&self, id: &str) -> Option<Shared<E>> {
        self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            s.cache.get_typed::<E>(resolved)
        })
    }

    /// Reads a relational [`EntityRecord`] as a cached [`Shared<R>`] (zero allocations on warm
    /// reads, automatically resolving rewritten `tmp:` IDs without allocating).
    #[inline]
    pub fn get_record<R: EntityRecord>(&self, id: &str) -> Option<Shared<R>> {
        self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            s.cache.get_record_shared::<R>(resolved)
        })
    }

    /// Returns all live typed [`Entity`] items in `E::TABLE` in deterministic ID order (zero
    /// allocations on warm reads).
    #[inline]
    pub fn list<E: Entity>(&self) -> Shared<Vec<Shared<E>>> {
        self.inner.state.with(|s| s.cache.table_typed::<E>())
    }

    /// Returns all live relational [`EntityRecord`] items in `R::TABLE` in deterministic ID order
    /// (zero allocations on warm reads).
    #[inline]
    pub fn list_records<R: EntityRecord>(&self) -> Shared<Vec<Shared<R>>> {
        self.inner
            .state
            .with(|s| s.cache.table_records_shared::<R>())
    }

    /// Computes the effective relational [`EntityRow`] for `(table, id)`.
    pub fn effective_row(&self, table: &str, id: &EntityId) -> Option<EntityRow> {
        self.inner.state.with(|s| {
            let resolved = s.outbox.resolve_id(id);
            s.cache.effective_row(table, resolved)
        })
    }

    /// Returns all live effective relational rows in `table` in deterministic ID order.
    pub fn effective_table(&self, table: &str) -> Vec<EntityRow> {
        self.inner.state.with(|s| s.cache.effective_table(table))
    }

    /// Returns the monotonic version of `(table, id)` (zero allocations).
    #[inline]
    pub fn record_version(&self, table: &str, id: &str) -> u32 {
        self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            s.cache.record_version(table, resolved)
        })
    }

    /// Returns the monotonic version of `table` (zero allocations).
    #[inline]
    pub fn table_version(&self, table: &str) -> u32 {
        self.inner.state.with(|s| s.cache.table_version(table))
    }

    /// Returns the highest server [`SnapshotStamp`] applied across all tables.
    #[inline]
    pub fn snapshot_stamp(&self) -> SnapshotStamp {
        self.inner.state.with(|s| s.cache.snapshot_stamp())
    }

    /// Upserts a typed [`Entity`] into `E::TABLE`, rebasing any active typed overlays strictly
    /// outside the store lock and waking observers once.
    pub fn upsert<E: Entity>(&self, item: E) {
        let (jobs, notifs, wake) = self.inner.state.with(|s| {
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            s.cache.upsert_typed_inner(item, 0, &mut changed, &mut jobs);
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            (jobs, s.cache.take_deferred_notifications(), wake)
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), None);
    }

    /// Upserts a batch of typed [`Entity`] items into `E::TABLE`, rebasing overlays outside the
    /// lock and issuing one coalesced notification/wake.
    pub fn upsert_batch<E: Entity>(&self, items: impl IntoIterator<Item = E>) {
        let (jobs, notifs, wake) = self.inner.state.with(|s| {
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            for item in items {
                s.cache.upsert_typed_inner(item, 0, &mut changed, &mut jobs);
            }
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            (jobs, s.cache.take_deferred_notifications(), wake)
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), None);
    }

    /// Deletes `(E::TABLE, id)` from server truth and wakes observers.
    pub fn delete<E: Entity>(&self, id: &str) {
        self.delete_raw(E::TABLE, id);
    }

    /// Deletes `(table, id)` from server truth and wakes observers.
    pub fn delete_raw(&self, table: &str, id: &str) {
        let (jobs, notifs, wake) = self.inner.state.with(|s| {
            let resolved = s.outbox.resolve_id_str(id).to_owned();
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            s.cache
                .delete_record_inner(table, &resolved, &mut changed, &mut jobs);
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            (jobs, s.cache.take_deferred_notifications(), wake)
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), None);
    }

    /// Applies an incoming realtime server row event without disturbing active overlays.
    pub fn apply_realtime_patch(&self, event: RealtimeRowPatch) -> bool {
        let (applied, notifs, wake) = self.inner.state.with(|s| {
            let applied = s.cache.apply_realtime_patch(event);
            let wake = (applied && s.cache.has_dirty())
                .then(|| s.wake_cb.clone())
                .flatten();
            (applied, s.cache.take_deferred_notifications(), wake)
        });
        dispatch_side_effects(notifs, wake, None);
        applied
    }

    /// Applies multiple relational table snapshots atomically at `stamp`.
    pub fn apply_multi_table_snapshot(
        &self,
        batches: Vec<TableSnapshotBatch>,
        stamp: SnapshotStamp,
    ) -> usize {
        let (applied, notifs, wake) = self.inner.state.with(|s| {
            let applied = s.cache.apply_multi_table_snapshot(batches, stamp);
            let wake = (applied > 0 && s.cache.has_dirty())
                .then(|| s.wake_cb.clone())
                .flatten();
            (applied, s.cache.take_deferred_notifications(), wake)
        });
        dispatch_side_effects(notifs, wake, None);
        applied
    }

    /// Applies a single relational table snapshot at `stamp`.
    pub fn apply_table_snapshot(
        &self,
        table: impl Into<String>,
        rows: impl IntoIterator<Item = EntityRow>,
        stamp: SnapshotStamp,
        replace_table: bool,
    ) -> bool {
        let (applied, notifs, wake) = self.inner.state.with(|s| {
            let applied = s
                .cache
                .apply_table_snapshot(table, rows, stamp, replace_table);
            let wake = (applied && s.cache.has_dirty())
                .then(|| s.wake_cb.clone())
                .flatten();
            (applied, s.cache.take_deferred_notifications(), wake)
        });
        dispatch_side_effects(notifs, wake, None);
        applied
    }

    /// Runs unreferenced row and tombstone GC on the underlying cache.
    pub fn gc_unreferenced(&self, max_tombstone_seq: u64) -> usize {
        self.inner
            .state
            .with(|s| s.cache.gc_unreferenced(max_tombstone_seq))
    }

    /// Applies an [`EntityOptimisticTx`] built outside the lock, folding all typed patch closures
    /// strictly outside the store lock and returning an [`EntityOptimisticHandle`] for rollback
    /// or settlement.
    pub fn apply_optimistic<F>(&self, build: F) -> EntityOptimisticHandle
    where
        F: FnOnce(&mut EntityOptimisticTx<'_>),
    {
        let mut tx = EntityOptimisticTx::new();
        build(&mut tx);
        if tx.ops.is_empty() {
            return EntityOptimisticHandle {
                mutation_id: MutationId(0),
                touched: Vec::new(),
            };
        }
        let mutation_id = next_mutation_id();
        let (touched, jobs, notifs, wake) = self.inner.state.with(|s| {
            let mut touched = Vec::new();
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            for op in tx.ops {
                let (table, raw_id, stored) = op.into_stored(mutation_id);
                let id = s.outbox.resolve_id(&raw_id).clone();
                let key = RecordKey::new(table.clone(), id.clone());
                s.cache
                    .push_stored_overlay_inner(table, id, stored, &mut changed, &mut jobs);
                if !touched.contains(&key) {
                    touched.push(key);
                }
            }
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            (touched, jobs, s.cache.take_deferred_notifications(), wake)
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), None);
        EntityOptimisticHandle {
            mutation_id,
            touched,
        }
    }

    /// Rolls back every optimistic overlay created by `handle`, rebasing surviving sibling
    /// overlays strictly outside the store lock.
    pub fn rollback_optimistic(&self, handle: &EntityOptimisticHandle) {
        if handle.mutation_id.0 == 0 {
            return;
        }
        let (jobs, notifs, wake) = self.inner.state.with(|s| {
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            let removed = s
                .cache
                .remove_overlay_inner(handle.mutation_id, &mut changed, &mut jobs);
            s.cache.notify_changed(&changed);
            let wake = (removed && s.cache.has_dirty())
                .then(|| s.wake_cb.clone())
                .flatten();
            (jobs, s.cache.take_deferred_notifications(), wake)
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), None);
    }

    /// Settles `handle` by retiring its optimistic overlays (revealing server truth and rebasing
    /// any sibling optimistic overlays strictly outside the lock).
    pub fn settle_optimistic(&self, handle: &EntityOptimisticHandle) {
        self.rollback_optimistic(handle);
    }

    /// Atomically promotes `tmp_id` -> `server_id` across the entity cache (both relational and
    /// typed foreign keys), subscriptions, overlays, and outbox queue, emitting a
    /// [`super::TempIdPromotion`] in `drain_dirty` and waking both UI and outbox observers.
    pub fn promote_temp_id(&self, table: &str, tmp_id: &EntityId, server_id: &EntityId) {
        if tmp_id == server_id {
            return;
        }
        let (jobs, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            s.outbox
                .rewrite_temp_id_in_queue_only(table, tmp_id, server_id);
            s.cache
                .rewrite_temp_id_inner(table, tmp_id, server_id, &mut changed, &mut jobs);
            s.cache.mark_outbox_dirty();
            s.cache.notify_changed(&changed);
            (
                jobs,
                s.cache.take_deferred_notifications(),
                s.wake_cb.clone(),
                s.outbox_wake_cb.clone(),
            )
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), outbox_wake);
    }

    /// Atomically settles `handle`'s optimistic overlays, promotes `tmp_id` -> `confirmed.entity_id()`
    /// across cache, foreign keys, subscriptions, and outbox, and upserts `confirmed` as server
    /// truth in ONE lock acquisition and ONE coalesced notification batch (zero UI flicker).
    pub fn commit_typed_promotion<E: Entity>(
        &self,
        handle: &EntityOptimisticHandle,
        tmp_id: &EntityId,
        confirmed: E,
    ) {
        let server_id = confirmed.entity_id();
        let promoted = tmp_id != &server_id;
        let (jobs, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            if handle.mutation_id.0 != 0 {
                let _ = s
                    .cache
                    .remove_overlay_inner(handle.mutation_id, &mut changed, &mut jobs);
            }
            if promoted {
                s.outbox
                    .rewrite_temp_id_in_queue_only(E::TABLE, tmp_id, &server_id);
                s.cache.rewrite_temp_id_inner(
                    E::TABLE,
                    tmp_id,
                    &server_id,
                    &mut changed,
                    &mut jobs,
                );
                s.cache.mark_outbox_dirty();
            }
            s.cache
                .upsert_typed_inner(confirmed, 0, &mut changed, &mut jobs);
            // Retain only the latest recompute job per record matching current `optimistic_rev`.
            let mut latest_jobs: Vec<EntityRecomputeJob> = Vec::with_capacity(jobs.len());
            for job in jobs.into_iter().rev() {
                if !latest_jobs.iter().any(|j| j.key == job.key)
                    && s.cache
                        .tables
                        .get(&job.key.table)
                        .and_then(|t| t.records.get(&job.key.id))
                        .is_some_and(|c| c.optimistic_rev == job.rev)
                {
                    latest_jobs.push(job);
                }
            }
            latest_jobs.reverse();
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            let outbox_wake = promoted.then(|| s.outbox_wake_cb.clone()).flatten();
            (
                latest_jobs,
                s.cache.take_deferred_notifications(),
                wake,
                outbox_wake,
            )
        });
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        dispatch_side_effects(notifs, recompute_wake.or(wake), outbox_wake);
    }

    fn recompute_jobs_outside_lock(
        &self,
        mut jobs: Vec<EntityRecomputeJob>,
    ) -> Option<WakeCallback> {
        let mut wake_out = None;
        while !jobs.is_empty() {
            let computed: Vec<_> = jobs
                .iter()
                .map(|job| {
                    (
                        job.key.clone(),
                        job.rev,
                        fold_entity_recompute_job(job),
                    )
                })
                .collect();
            jobs.clear();

            let wake = self.inner.state.with(|s| {
                let mut wake_cb = None;
                for (key, rev, result) in computed {
                    if let Some(tbl) = s.cache.tables.get_mut(&key.table)
                        && let Some(cell) = tbl.records.get_mut(&key.id)
                    {
                        if cell.optimistic_rev == rev {
                            cell.materialized_typed = result;
                            s.cache.mark_record_dirty(&key.table, &key.id);
                            wake_cb = s.wake_cb.clone();
                        } else if let Some(retry) =
                            cell.prepare_recompute_job(&key.table, &key.id)
                        {
                            jobs.push(retry);
                        }
                    }
                }
                wake_cb
            });
            if wake.is_some() {
                wake_out = wake;
            }
        }
        wake_out
    }
}

pub(super) fn dispatch_side_effects(
    notifs: PendingNotifications,
    wake: Option<WakeCallback>,
    outbox_wake: Option<WakeCallback>,
) {
    notifs.fire();
    if let Some(cb) = wake {
        cb();
    }
    if let Some(cb) = outbox_wake {
        cb();
    }
}
