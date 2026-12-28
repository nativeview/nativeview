//! [`QueryClient`] optimistic apply, rollback, atomic settlement, and [`OptimisticAction`]
//! execution helpers.

use nativeview_rpc::{CallReply, MaybeSend, MaybeSync, ProcId, RpcCodec, RpcError, Tag64, Transport};

use crate::engine::{query_key_hash, run_side_effects, QueryClient};
use crate::slab::{DeferredDrops, QuerySlotId, FLAG_SUBSCRIBED_ALL};
use crate::state::WakeCallback;
use crate::types::{MutationId, QueryHandle, Shared};

use super::action::OptimisticAction;
use super::layer::{
    apply_layer_to_slot, mark_mutation_settling, prepare_recompute_job_collecting,
    remove_mutation_layers,
};
use super::tx::{OptimisticHandle, OptimisticTx, PendingPatchOp, VisibleSlotSnapshot};

#[inline]
fn slot_accepts_typed_patch(meta: &crate::slab::QueryMeta, payload: &crate::slab::QueryPayload) -> bool {
    meta.has_data()
        || payload.effective_optimistic.is_some()
        || payload.optimistic_layers.iter().any(|l| l.can_seed)
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> QueryClient<T, C> {
    fn resolve_snapshot_ops<'a>(
        &self,
        ops: Vec<PendingPatchOp<'a, C>>,
    ) -> Vec<PendingPatchOp<'a, C>> {
        let mut proc_ids: Vec<ProcId> = Vec::new();
        for op in &ops {
            if let PendingPatchOp::AllOfProcWithSnapshot { proc_id, .. } = op
                && !proc_ids.contains(proc_id)
            {
                proc_ids.push(*proc_id);
            }
        }

        // Phase 0: brief cache lock to clone visible snapshots / lazy raw bytes for every
        // target procedure; zero user callbacks and zero value drops occur under `CacheLock`.
        let proc_snapshots: Vec<(ProcId, Vec<VisibleSlotSnapshot>)> =
            self.inner.state.with(|s| {
                let mut grouped: Vec<(ProcId, Vec<VisibleSlotSnapshot>)> = proc_ids
                    .iter()
                    .copied()
                    .map(|id| (id, Vec::new()))
                    .collect();
                for idx in 0..s.metas.len() {
                    let meta = s.metas[idx];
                    if meta.is_free() {
                        continue;
                    }
                    let Some((_, out)) = grouped.iter_mut().find(|(id, _)| *id == meta.proc_id)
                    else {
                        continue;
                    };
                    let payload = &s.payloads[idx];
                    if !slot_accepts_typed_patch(&meta, payload) {
                        continue;
                    }
                    if let Some(vis) = payload.visible_data() {
                        out.push(VisibleSlotSnapshot::Ready(Shared::clone(vis)));
                    } else if meta.has_data()
                        && let Some(raw) = payload.raw_response.as_ref()
                    {
                        let layers = payload
                            .optimistic_layers
                            .iter()
                            .map(|l| Shared::clone(&l.apply))
                            .collect();
                        out.push(VisibleSlotSnapshot::LazyRaw {
                            raw: raw.clone(),
                            layers,
                        });
                    } else if payload.optimistic_layers.iter().any(|l| l.can_seed) {
                        let layers = payload
                            .optimistic_layers
                            .iter()
                            .map(|l| Shared::clone(&l.apply))
                            .collect();
                        out.push(VisibleSlotSnapshot::SeededLayers { layers });
                    }
                }
                grouped
            });

        // Strictly outside `CacheLock`: decode lazy entries, run each `collect` closure once to
        // build its immutable `Shared<Ctx>`, and drop temporary snapshots + unused closures.
        let mut resolved = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                PendingPatchOp::AllOfProcWithSnapshot { proc_id, resolve } => {
                    let snaps = proc_snapshots
                        .iter()
                        .find(|(id, _)| *id == proc_id)
                        .map_or(&[][..], |(_, v)| v.as_slice());
                    if !snaps.is_empty()
                        && let Some(make_layer) = resolve(&self.inner.codec, snaps)
                    {
                        resolved.push(PendingPatchOp::AllOfProc {
                            proc_id,
                            make_layer,
                        });
                    }
                }
                other => resolved.push(other),
            }
        }
        drop(proc_snapshots);
        resolved
    }

    /// Applies an [`OptimisticTx`] built outside the cache lock and returns an [`OptimisticHandle`]
    /// for settling or rolling back.
    pub fn apply_optimistic<F>(&self, build: F) -> OptimisticHandle
    where
        F: FnOnce(&mut OptimisticTx<'_, C>),
    {
        let mut tx = OptimisticTx::new(&self.inner.codec);
        build(&mut tx);
        if tx.ops.is_empty() {
            return OptimisticHandle {
                mutation_id: MutationId(0),
                touched: Vec::new(),
            };
        }
        let ops = if tx
            .ops
            .iter()
            .any(|op| matches!(op, PendingPatchOp::AllOfProcWithSnapshot { .. }))
        {
            self.resolve_snapshot_ops(tx.ops)
        } else {
            tx.ops
        };
        if ops.is_empty() {
            return OptimisticHandle {
                mutation_id: MutationId(0),
                touched: Vec::new(),
            };
        }

        let now_ms = self.inner.clock.now_ms();
        let (handle, jobs, wake, waiters, tag_cb, drops) = self.inner.state.with(|s| {
            let mutation_id = MutationId(s.next_mutation_id);
            s.next_mutation_id = s.next_mutation_id.wrapping_add(1).max(1);

            let mut touched = Vec::new();
            let mut wake_cb: Option<WakeCallback> = None;
            let mut waiters = Vec::new();
            let mut drops = DeferredDrops::default();
            let mut interest_changed = false;

            // Borrow `&ops` so every `make_layer` closure / captured payload drops strictly
            // outside `CacheLock`.
            for op in &ops {
                match op {
                    PendingPatchOp::ExactKey {
                        proc_id,
                        encoded_args,
                        make_layer,
                    } => {
                        let key_hash = query_key_hash(*proc_id, encoded_args);
                        if let Some(slot) = s.lookup_slot(*proc_id, key_hash, encoded_args) {
                            let idx = slot.index();
                            if slot_accepts_typed_patch(&s.metas[idx], &s.payloads[idx]) {
                                apply_layer_to_slot(&mut s.payloads[idx], make_layer(mutation_id));
                                let h = QueryHandle {
                                    slot,
                                    generation: s.metas[idx].slot_gen,
                                };
                                if !touched.contains(&h) {
                                    touched.push(h);
                                }
                            }
                        }
                    }
                    PendingPatchOp::UpsertKey {
                        proc_id,
                        proc_name,
                        encoded_args,
                        tags,
                        make_layer,
                    } => {
                        let key_hash = query_key_hash(*proc_id, encoded_args);
                        let h = if let Some(slot) = s.lookup_slot(*proc_id, key_hash, encoded_args)
                        {
                            let idx = slot.index();
                            if s.payloads[idx].proc_name.is_empty() {
                                s.payloads[idx].proc_name = proc_name;
                            }
                            if s.attach_slot_tags(slot, tags.as_slice(), tags.is_overflow_all()) {
                                interest_changed = true;
                            }
                            QueryHandle {
                                slot,
                                generation: s.metas[idx].slot_gen,
                            }
                        } else {
                            let target_cap = self.inner.config.max_entries.saturating_sub(1);
                            s.gc_sweep(now_ms, 16, target_cap, &mut waiters, &mut drops);
                            s.insert_slot(
                                *proc_id,
                                proc_name,
                                key_hash,
                                encoded_args.clone(),
                                self.inner.config.default_options,
                                tags.as_slice(),
                                tags.is_overflow_all(),
                                now_ms,
                            )
                        };
                        let idx = h.slot.index();
                        apply_layer_to_slot(&mut s.payloads[idx], make_layer(mutation_id));
                        if !touched.contains(&h) {
                            touched.push(h);
                        }
                    }
                    PendingPatchOp::ByTag {
                        proc_id,
                        tag,
                        make_layer,
                    } => {
                        let mut slots = Vec::new();
                        s.tags.for_each_slot(*tag, |slot| slots.push(slot));
                        for slot in slots {
                            let idx = slot.index();
                            if !s.metas[idx].is_free()
                                && s.metas[idx].proc_id == *proc_id
                                && slot_accepts_typed_patch(&s.metas[idx], &s.payloads[idx])
                            {
                                apply_layer_to_slot(&mut s.payloads[idx], make_layer(mutation_id));
                                let h = QueryHandle {
                                    slot,
                                    generation: s.metas[idx].slot_gen,
                                };
                                if !touched.contains(&h) {
                                    touched.push(h);
                                }
                            }
                        }
                    }
                    PendingPatchOp::AllOfProc {
                        proc_id,
                        make_layer,
                    } => {
                        for idx in 0..s.metas.len() {
                            if !s.metas[idx].is_free()
                                && s.metas[idx].proc_id == *proc_id
                                && slot_accepts_typed_patch(&s.metas[idx], &s.payloads[idx])
                            {
                                let slot = QuerySlotId(idx as u32);
                                apply_layer_to_slot(&mut s.payloads[idx], make_layer(mutation_id));
                                let h = QueryHandle {
                                    slot,
                                    generation: s.metas[idx].slot_gen,
                                };
                                if !touched.contains(&h) {
                                    touched.push(h);
                                }
                            }
                        }
                    }
                    PendingPatchOp::AllOfProcWithSnapshot { .. } => {}
                }
            }

            let mut jobs = Vec::with_capacity(touched.len());
            for &qh in &touched {
                if !s.is_live(qh) {
                    continue;
                }
                let idx = qh.slot.index();
                if let Some(job) = prepare_recompute_job_collecting(
                    qh.slot,
                    &mut s.metas[idx],
                    &mut s.payloads[idx],
                    &mut drops.values,
                ) {
                    jobs.push(job);
                } else if let Some(cb) = s.mark_dirty(qh.slot) {
                    wake_cb = Some(cb);
                }
            }

            let tag_cb = interest_changed
                .then(|| s.tag_interest_cb.clone())
                .flatten();

            (
                OptimisticHandle {
                    mutation_id,
                    touched,
                },
                jobs,
                wake_cb,
                waiters,
                tag_cb,
                drops,
            )
        });

        drop(ops);
        drop(drops);
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        run_side_effects(recompute_wake.or(wake), waiters);
        if let Some(cb) = tag_cb {
            cb();
        }
        handle
    }

    /// Rolls back all optimistic layers belonging to `handle` without disturbing sibling mutations,
    /// recomputing remaining layers strictly outside the cache lock.
    pub fn rollback_optimistic(&self, handle: &OptimisticHandle) {
        let (jobs, wake, drops) = self.inner.state.with(|s| {
            let mut wake_cb: Option<WakeCallback> = None;
            let mut jobs = Vec::new();
            let mut drops = DeferredDrops::default();
            for &qh in &handle.touched {
                if !s.is_live(qh) {
                    continue;
                }
                let idx = qh.slot.index();
                if remove_mutation_layers(
                    &mut s.payloads[idx],
                    handle.mutation_id,
                    &mut drops.layers,
                ) {
                    if let Some(job) = prepare_recompute_job_collecting(
                        qh.slot,
                        &mut s.metas[idx],
                        &mut s.payloads[idx],
                        &mut drops.values,
                    ) {
                        jobs.push(job);
                    } else if let Some(cb) = s.mark_dirty(qh.slot) {
                        wake_cb = Some(cb);
                    }
                }
            }
            (jobs, wake_cb, drops)
        });
        drop(drops);
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        if let Some(cb) = recompute_wake.or(wake) {
            cb();
        }
    }

    /// Marks all slots touched by `handle` as invalidated and arms their optimistic layers to
    /// retire automatically once the post-action refetch commits (zero UI flicker).
    pub fn settle_optimistic(&self, handle: &OptimisticHandle) -> Vec<QueryHandle> {
        self.settle_action_atomically(handle, &[], false)
    }

    /// Single-lock atomic post-action settlement: applies wildcard/tag invalidations AND arms
    /// optimistic layers to settle on the exact post-invalidation `fetch_gen` with ONE
    /// `invalidate_slot` per slot and ONE `wake_cb()` call after releasing the lock.
    pub(crate) fn settle_action_atomically(
        &self,
        opt_handle: &OptimisticHandle,
        tags: &[Tag64],
        invalidate_all: bool,
    ) -> Vec<QueryHandle> {
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (to_refetch, jobs, waiters, wake, sync_cb, drops) = self.inner.state.with(|s| {
            let mut active = Vec::new();
            let mut jobs = Vec::new();
            let mut waiters = Vec::new();
            let mut drops = DeferredDrops::default();
            let mut invalidated_slots = Vec::new();
            let mut touched_any = false;

            if invalidate_all {
                touched_any = s.invalidate_all_slots(now_i64, Some(&mut active), &mut waiters);
                invalidated_slots.extend_from_slice(&s.active_slots);
            } else {
                for &tag in tags {
                    let mut slots = Vec::new();
                    s.tags.for_each_slot(tag, |slot| slots.push(slot));
                    for slot in slots {
                        if !invalidated_slots.contains(&slot) {
                            s.invalidate_slot(slot, now_i64, Some(&mut active), &mut waiters);
                            invalidated_slots.push(slot);
                            touched_any = true;
                        }
                    }
                }
                if !tags.is_empty() && s.subscribed_all_count > 0 {
                    for idx in 0..s.metas.len() {
                        if !s.metas[idx].is_free()
                            && (s.metas[idx].flags & FLAG_SUBSCRIBED_ALL) != 0
                        {
                            let slot = QuerySlotId(idx as u32);
                            if !invalidated_slots.contains(&slot) {
                                s.invalidate_slot(slot, now_i64, Some(&mut active), &mut waiters);
                                invalidated_slots.push(slot);
                                touched_any = true;
                            }
                        }
                    }
                }
            }

            for &qh in &opt_handle.touched {
                if !s.is_live(qh) {
                    continue;
                }
                if !invalidated_slots.contains(&qh.slot) {
                    s.invalidate_slot(qh.slot, now_i64, Some(&mut active), &mut waiters);
                    invalidated_slots.push(qh.slot);
                    touched_any = true;
                }
                let idx = qh.slot.index();
                let target_gen = s.metas[idx].fetch_gen;
                if mark_mutation_settling(&mut s.payloads[idx], opt_handle.mutation_id, target_gen)
                {
                    let _ = s.mark_dirty(qh.slot);
                    touched_any = true;
                }
                if s.metas[idx].subscriber_count == 0
                    && remove_mutation_layers(
                        &mut s.payloads[idx],
                        opt_handle.mutation_id,
                        &mut drops.layers,
                    )
                    && let Some(job) = prepare_recompute_job_collecting(
                        qh.slot,
                        &mut s.metas[idx],
                        &mut s.payloads[idx],
                        &mut drops.values,
                    )
                {
                    jobs.push(job);
                }
            }

            let wake = if touched_any || invalidate_all {
                s.wake_cb.clone()
            } else {
                None
            };
            let sync_cb = if invalidate_all || !tags.is_empty() {
                s.sync_cb.clone()
            } else {
                None
            };
            (active, jobs, waiters, wake, sync_cb, drops)
        });
        drop(drops);
        let recompute_wake = self.recompute_jobs_outside_lock(jobs);
        run_side_effects(recompute_wake.or(wake), waiters);
        if let Some(cb) = sync_cb {
            if invalidate_all {
                cb(now_i64, crate::sync::SyncMessageRef::InvalidateAll);
            } else if !tags.is_empty() {
                cb(now_i64, crate::sync::SyncMessageRef::InvalidateTags(tags));
            }
        }
        to_refetch
    }

    /// Executes an [`OptimisticAction`] procedure, automatically applying
    /// [`OptimisticAction::apply_optimistic`] before sending the RPC and settling or rolling back
    /// atomically on completion or cancellation.
    pub async fn execute_optimistic_action<P>(
        &self,
        args: &P::Args,
    ) -> Result<(CallReply<P::Output>, Vec<QueryHandle>), RpcError<P::Error>>
    where
        P: OptimisticAction<C>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        self.execute_action_optimistic::<P, _>(args, |tx| P::apply_optimistic(args, tx))
            .await
    }

    /// Executes an [`OptimisticAction`] procedure, applying both query-cache and
    /// [`crate::entity::EntityStore`] optimistic patches synchronously before dispatch and
    /// settling or rolling back both stores atomically on completion or cancellation.
    pub async fn execute_optimistic_action_with_entities<P>(
        &self,
        args: &P::Args,
        entities: &crate::entity::EntityStore,
    ) -> Result<(CallReply<P::Output>, Vec<QueryHandle>), RpcError<P::Error>>
    where
        P: OptimisticAction<C>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        struct EntityOptGuard<'a> {
            entities: &'a crate::entity::EntityStore,
            start_epoch: u64,
            handle: Option<crate::entity::EntityOptimisticHandle>,
        }
        impl Drop for EntityOptGuard<'_> {
            fn drop(&mut self) {
                if let Some(h) = self.handle.take()
                    && h.touched_count() > 0
                    && self.entities.clear_epoch() == self.start_epoch
                {
                    self.entities.rollback_optimistic(&h);
                }
            }
        }

        let start_epoch = entities.clear_epoch();
        let entity_handle = entities.apply_optimistic(|tx| P::apply_entity_optimistic(args, tx));
        let mut entity_guard = EntityOptGuard {
            entities,
            start_epoch,
            handle: (entity_handle.touched_count() > 0).then_some(entity_handle),
        };
        let res = self
            .execute_action_optimistic::<P, _>(args, |tx| P::apply_optimistic(args, tx))
            .await;
        match res {
            Ok(ok) => {
                let handle = entity_guard.handle.take();
                if entities.clear_epoch() == start_epoch {
                    P::on_settled(args, &ok.0.value, entities);
                    if let Some(h) = handle {
                        entities.settle_optimistic(&h);
                    }
                }
                Ok(ok)
            }
            Err(err) => Err(err),
        }
    }
}
