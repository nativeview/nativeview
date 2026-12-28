//! Outbox queue, undo/redo, persistence, and flusher-settlement methods on [`super::EntityStore`].

use core::sync::atomic::Ordering;

use crate::outbox::{
    CommitOutcome, ConflictPolicy, ConflictResolution, DispatchToken, MutationKind, MutationQueue,
    MutationStatus, OutboxError, OutboxFailureKind, OutboxLock, OutboxLockLease, OutboxSummary,
    QueuedMutation, RecordMutation, TerminalFailurePolicy,
};
use crate::persist::{PersistError, QueryPersister};
use crate::types::MutationId;

use super::store::{EntityStore, EntityStoreState};
use super::table::EntityRecordStatus;
use super::types::{EntityRow, SnapshotStamp};
use super::value::{Entity, EntityId, EntityRecord, TEMP_ID_PREFIX};
use super::{EntityCache, PendingNotifications};

impl EntityStore {
    /// Returns the zero-allocation optimistic/outbox status of typed record `(E::TABLE, id)`.
    #[inline]
    pub fn record_status<E: Entity>(&self, id: &str) -> EntityRecordStatus {
        self.record_status_raw(E::TABLE, id)
    }

    /// Returns the zero-allocation optimistic/outbox status of `(table, id)` combining active
    /// overlays and queued outbox mutations.
    #[inline]
    pub fn record_status_raw(&self, table: &str, id: &str) -> EntityRecordStatus {
        self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            let mut st = s.cache.record_overlay_status(table, resolved);
            let (pending, failed, conflicted) = s.outbox.record_counts(table, resolved);
            st.pending_mutations = pending;
            st.failed_mutations = failed;
            st.conflicted_mutations = conflicted;
            if pending > 0 || failed > 0 || conflicted > 0 {
                st.is_optimistic = true;
            }
            st
        })
    }

    /// Returns `true` when any record in `table` has an active optimistic overlay or queued
    /// outbox mutation (zero heap allocations).
    #[inline]
    pub fn is_table_optimistic(&self, table: &str) -> bool {
        self.inner.state.with(|s| {
            s.cache
                .tables
                .get(table)
                .is_some_and(|tbl| tbl.records.values().any(|c| !c.overlays.is_empty()))
                || s.outbox.mutations().iter().any(|m| m.table == table)
        })
    }

    /// Returns the most recent outbox failure reason recorded for `(table, id)`, if any.
    pub fn record_error(&self, table: &str, id: &str) -> Option<String> {
        self.inner.state.with(|s| {
            s.outbox
                .last_error_for_record(table, id)
                .map(str::to_owned)
        })
    }

    /// Resolves a `tmp:` ID to its promoted server ID if already rewritten.
    pub fn resolve_id(&self, id: &EntityId) -> EntityId {
        self.inner.state.with(|s| s.outbox.resolve_id(id).clone())
    }

    fn mutate_outbox<T>(
        &self,
        f: impl FnOnce(&mut EntityStoreState, u64) -> (T, bool),
    ) -> T {
        let now_ms = self.inner.clock.now_ms();
        let (res, jobs, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let (res, changed) = f(s, now_ms);
            if changed {
                s.cache.mark_outbox_dirty();
            }
            (
                res,
                s.cache.take_deferred_jobs(),
                s.cache.take_deferred_notifications(),
                changed.then(|| s.wake_cb.clone()).flatten(),
                changed.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        self.flush_deferred(jobs, notifs, wake, outbox_wake);
        res
    }

    /// An id for a record that the server has not named yet. See [`MutationQueue::new_temp_id`].
    #[must_use]
    pub fn new_temp_id(&self) -> EntityId {
        self.inner.state.with(|s| s.outbox.new_temp_id())
    }

    /// Enqueues a durable optimistic mutation into the integrated [`MutationQueue`], applying its
    /// overlay immediately and waking UI and outbox flushers outside the lock.
    pub fn enqueue_outbox(
        &self,
        table: impl Into<String>,
        record_id: impl Into<EntityId>,
        kind: MutationKind,
    ) -> Result<MutationId, OutboxError> {
        self.mutate_outbox(|s, now_ms| {
            let res = s
                .outbox
                .try_enqueue(&mut s.cache, table, record_id, kind, now_ms);
            let ok = res.is_ok();
            (res, ok)
        })
    }

    /// Enqueues changes of any number of records as one undo step: all of them, or none if they do not fit.
    ///
    /// Everyone is told once. Returns the id of every change, in order.
    pub fn enqueue_outbox_step(
        &self,
        changes: impl IntoIterator<Item = RecordMutation>,
    ) -> Result<Vec<MutationId>, OutboxError> {
        // Whoever makes the changes may read the store for them.
        let changes: Vec<RecordMutation> = changes.into_iter().collect();
        self.mutate_outbox_step(|s, now_ms| s.outbox.try_enqueue_step(&mut s.cache, changes, now_ms))
    }

    fn mutate_outbox_step(
        &self,
        f: impl FnOnce(&mut EntityStoreState, u64) -> Result<Vec<MutationId>, OutboxError>,
    ) -> Result<Vec<MutationId>, OutboxError> {
        self.mutate_outbox(|s, now_ms| {
            let res = f(s, now_ms);
            let changed = res.as_ref().is_ok_and(|ids| !ids.is_empty());
            (res, changed)
        })
    }

    /// Convenience helper enqueueing an `Insert` mutation for a typed [`EntityRecord`].
    pub fn enqueue_record_insert<R: EntityRecord>(
        &self,
        record: &R,
    ) -> Result<MutationId, OutboxError> {
        self.enqueue_outbox(
            R::TABLE,
            record.entity_id(),
            MutationKind::Insert {
                fields: record.to_fields(),
            },
        )
    }

    /// Returns a zero-allocation aggregate [`OutboxSummary`].
    #[inline]
    pub fn outbox_summary(&self) -> OutboxSummary {
        self.inner.state.with(|s| s.outbox.summary())
    }

    /// Toggles offline gating; wakes UI observers on any change and wakes the outbox flusher on
    /// `offline -> online`.
    pub fn set_offline(&self, offline: bool) {
        let (wake, outbox_wake) = self.inner.state.with(|s| {
            let was_offline = s.outbox.is_offline();
            s.outbox.set_offline(offline);
            if was_offline == offline {
                return (None, None);
            }
            s.cache.mark_outbox_dirty();
            (
                s.wake_cb.clone(),
                (!offline).then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbox_wake {
            cb();
        }
    }

    /// Returns `true` when offline dispatch gating is active.
    #[inline]
    pub fn is_offline(&self) -> bool {
        self.inner.state.with(|s| s.outbox.is_offline())
    }

    /// Manually transitions a `Failed` or `Conflicted` outbox mutation back to `Pending`.
    pub fn retry_mutation(&self, id: MutationId) -> bool {
        let (retried, wake, outbox_wake) = self.inner.state.with(|s| {
            let target = s
                .outbox
                .mutations()
                .iter()
                .find(|m| m.id == id)
                .map(|m| (m.table.clone(), m.record_id.clone()));
            let retried = s.outbox.retry(id);
            if retried {
                self.inner.retry_epoch.fetch_add(1, Ordering::Release);
                s.cache.mark_outbox_dirty();
                if let Some((table, rid)) = target {
                    s.cache.mark_record_status_dirty(&table, &rid);
                }
            }
            (
                retried,
                retried.then(|| s.wake_cb.clone()).flatten(),
                retried.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbox_wake {
            cb();
        }
        retried
    }

    /// Re-arms every retryable `Failed` outbox mutation back to immediate `Pending`.
    pub fn retry_all_failed(&self) -> usize {
        let (count, wake, outbox_wake) = self.inner.state.with(|s| {
            let targets: Vec<(String, EntityId)> = s
                .outbox
                .mutations()
                .iter()
                .filter(|m| m.status == MutationStatus::Failed)
                .map(|m| (m.table.clone(), m.record_id.clone()))
                .collect();
            let count = s.outbox.retry_all_failed();
            if count > 0 {
                self.inner.retry_epoch.fetch_add(1, Ordering::Release);
                s.cache.mark_outbox_dirty();
                for (table, rid) in targets {
                    s.cache.mark_record_status_dirty(&table, &rid);
                }
            }
            (
                count,
                (count > 0).then(|| s.wake_cb.clone()).flatten(),
                (count > 0).then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbox_wake {
            cb();
        }
        count
    }

    /// Discards `id`, rolls back its overlay, and cascades to any dependent `tmp:` mutations.
    pub fn discard_mutation(&self, id: MutationId) -> Vec<MutationId> {
        self.mutate_outbox(|s, _| {
            let discarded = s.outbox.discard(&mut s.cache, id);
            let any = !discarded.is_empty();
            (discarded, any)
        })
    }

    /// Discards every `TerminalFailed` outbox mutation and cascades to dependent `tmp:` mutations.
    pub fn discard_terminal_failed(&self) -> Vec<MutationId> {
        self.mutate_outbox(|s, _| {
            let discarded = s.outbox.discard_terminal_failed(&mut s.cache);
            let any = !discarded.is_empty();
            (discarded, any)
        })
    }

    /// Returns a cloned snapshot of all `Failed` and `TerminalFailed` queued mutations.
    pub fn failed_mutations(&self) -> Vec<QueuedMutation> {
        self.inner.state.with(|s| {
            s.outbox
                .mutations()
                .iter()
                .filter(|m| {
                    matches!(
                        m.status,
                        MutationStatus::Failed | MutationStatus::TerminalFailed
                    )
                })
                .cloned()
                .collect()
        })
    }

    /// Returns a cloned snapshot of all `Conflicted` queued mutations.
    pub fn conflicted_mutations(&self) -> Vec<QueuedMutation> {
        self.inner.state.with(|s| {
            s.outbox
                .mutations()
                .iter()
                .filter(|m| m.status == MutationStatus::Conflicted)
                .cloned()
                .collect()
        })
    }

    /// Undoes the last step in the integrated outbox. Returns the changes that do so, none if there is no step.
    pub fn undo(&self) -> Result<Vec<MutationId>, OutboxError> {
        self.mutate_outbox_step(|s, now_ms| s.outbox.try_undo(&mut s.cache, now_ms))
    }

    /// Redoes the step that was undone last. Returns the changes that do so, none if there is no step.
    pub fn redo(&self) -> Result<Vec<MutationId>, OutboxError> {
        self.mutate_outbox_step(|s, now_ms| s.outbox.try_redo(&mut s.cache, now_ms))
    }

    /// Returns `true` when there is a step to undo.
    #[inline]
    pub fn can_undo(&self) -> bool {
        self.inner.state.with(|s| s.outbox.can_undo())
    }

    /// Returns `true` when there is an undone step to redo.
    #[inline]
    pub fn can_redo(&self) -> bool {
        self.inner.state.with(|s| s.outbox.can_redo())
    }

    /// Persists the integrated outbox atomically through [`OutboxLock::write_fenced`].
    pub fn persist_outbox_fenced<P: QueryPersister, L: OutboxLock>(
        &self,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
    ) -> Result<usize, OutboxError> {
        let now_ms = self.inner.clock.now_ms();
        self.inner.state.with(|s| {
            s.outbox
                .persist_fenced(persister, storage_key, lock, lease, now_ms)
        })
    }

    /// Adopts a persisted cross-tab outbox into this store's cache and replaces its queue,
    /// waking both UI and outbox flushers outside the lock.
    pub fn adopt_outbox<P: QueryPersister, L: OutboxLock>(
        &self,
        persister: &P,
        storage_key: &str,
        lock: &L,
        owner_id: &str,
        lock_ttl_ms: u64,
    ) -> Result<Option<OutboxLockLease>, PersistError> {
        let now_ms = self.inner.clock.now_ms();
        let (res, jobs, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let res = MutationQueue::adopt(
                persister,
                storage_key,
                lock,
                owner_id,
                lock_ttl_ms,
                now_ms,
                &mut s.cache,
            );
            match res {
                Ok(Some((adopted, lease))) => {
                    s.outbox = adopted;
                    s.cache.mark_outbox_dirty();
                    (
                        Ok(Some(lease)),
                        s.cache.take_deferred_jobs(),
                        s.cache.take_deferred_notifications(),
                        s.wake_cb.clone(),
                        s.outbox_wake_cb.clone(),
                    )
                }
                Ok(None) => (
                    Ok(None),
                    s.cache.take_deferred_jobs(),
                    PendingNotifications::default(),
                    None,
                    None,
                ),
                Err(err) => (
                    Err(err),
                    s.cache.take_deferred_jobs(),
                    PendingNotifications::default(),
                    None,
                    None,
                ),
            }
        });
        self.flush_deferred(jobs, notifs, wake, outbox_wake);
        res
    }

    /// Atomically persists an empty outbox and clears local outbox/overlays on durable success.
    pub fn clear_outbox_persisted<P: QueryPersister, L: OutboxLock>(
        &self,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
    ) -> Result<(), OutboxError> {
        self.mutate_outbox(|s, now_ms| {
            let res = s.outbox.clear_persisted(
                &mut s.cache,
                persister,
                storage_key,
                lock,
                lease,
                now_ms,
            );
            let ok = res.is_ok();
            (res, ok)
        })
    }

    /// Executes a scoped synchronous closure with direct access to both [`EntityCache`] and
    /// [`MutationQueue`], flushing deferred notifications and wakes strictly after the lock drops.
    pub fn with_cache_and_outbox<R>(
        &self,
        f: impl FnOnce(&mut EntityCache, &mut MutationQueue) -> R,
    ) -> R {
        let (out, jobs, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let before = (s.outbox.summary(), s.outbox.can_undo(), s.outbox.can_redo());
            let out = f(&mut s.cache, &mut s.outbox);
            let after = (s.outbox.summary(), s.outbox.can_undo(), s.outbox.can_redo());
            if before != after {
                s.cache.mark_outbox_dirty();
                if (after.0.failed < before.0.failed || after.0.conflicted < before.0.conflicted)
                    && after.0.pending > before.0.pending
                {
                    self.inner.retry_epoch.fetch_add(1, Ordering::Release);
                }
            }
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            (
                out,
                s.cache.take_deferred_jobs(),
                s.cache.take_deferred_notifications(),
                wake,
                s.outbox_wake_cb.clone(),
            )
        });
        self.flush_deferred(jobs, notifs, wake, outbox_wake);
        out
    }

    // -------------------------------------------------------------------------
    // Internal helpers for `crate::outbox::driver`
    // -------------------------------------------------------------------------

    fn settle_epoch<R>(
        &self,
        dispatch_clear_epoch: u64,
        default: R,
        wake_outbox: bool,
        f: impl FnOnce(&mut EntityStoreState) -> (R, bool),
    ) -> R {
        let (res, jobs, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            if self.clear_epoch() != dispatch_clear_epoch {
                return (
                    default,
                    Vec::new(),
                    PendingNotifications::default(),
                    None,
                    None,
                );
            }
            let (res, ok) = f(s);
            if ok {
                s.cache.mark_outbox_dirty();
            }
            (
                res,
                s.cache.take_deferred_jobs(),
                s.cache.take_deferred_notifications(),
                ok.then(|| s.wake_cb.clone()).flatten(),
                (ok && wake_outbox)
                    .then(|| s.outbox_wake_cb.clone())
                    .flatten(),
            )
        });
        self.flush_deferred(jobs, notifs, wake, outbox_wake);
        res
    }

    pub(crate) fn begin_next_outbox_dispatch(
        &self,
        now_ms: u64,
    ) -> Option<(QueuedMutation, DispatchToken, u64)> {
        let (res, wake) = self.inner.state.with(|s| {
            let id = s.outbox.next_dispatchable(now_ms).first()?.id;
            let token = s.outbox.begin_dispatch(id, now_ms)?;
            let mutation = s.outbox.mutations().iter().find(|m| m.id == id)?.clone();
            s.cache.mark_outbox_dirty();
            s.cache
                .mark_record_status_dirty(&mutation.table, &mutation.record_id);
            Some(((mutation, token, self.clear_epoch()), s.wake_cb.clone()))
        })?;
        if let Some(cb) = wake {
            cb();
        }
        Some(res)
    }

    pub(crate) fn next_outbox_wakeup_ms(&self, now_ms: u64) -> Option<u64> {
        self.inner.state.with(|s| s.outbox.next_wakeup_ms(now_ms))
    }

    pub(crate) fn settle_outbox_commit(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
        outcome: CommitOutcome,
    ) -> bool {
        self.settle_epoch(dispatch_clear_epoch, false, true, |s| {
            let committed = s.outbox.commit_mutation(&mut s.cache, token, outcome);
            (committed, committed)
        })
    }

    pub(crate) fn settle_outbox_failure(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
        failure: OutboxFailureKind,
        policy: TerminalFailurePolicy,
        now_ms: u64,
    ) -> bool {
        self.settle_epoch(dispatch_clear_epoch, false, true, |s| {
            let target = mutation_target(&s.outbox, token.mutation_id);
            let (accepted, _) =
                s.outbox
                    .mark_failed_with_policy(&mut s.cache, token, failure, policy, now_ms);
            if accepted && let Some((table, rid)) = target {
                s.cache.mark_record_status_dirty(&table, &rid);
            }
            (accepted, accepted)
        })
    }

    pub(crate) fn settle_outbox_conflict(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
        server_row: EntityRow,
        stamp: SnapshotStamp,
        policy: ConflictPolicy,
    ) -> Option<ConflictResolution> {
        self.settle_epoch(dispatch_clear_epoch, None, true, |s| {
            let target = mutation_target(&s.outbox, token.mutation_id);
            let res = s
                .outbox
                .resolve_conflict(&mut s.cache, token, server_row, stamp, policy);
            let ok = res.is_some();
            if ok && let Some((table, rid)) = target {
                s.cache.mark_record_status_dirty(&table, &rid);
            }
            (res, ok)
        })
    }

    pub(crate) fn settle_outbox_unauthorized(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
    ) -> bool {
        self.settle_epoch(dispatch_clear_epoch, false, false, |s| {
            let target = mutation_target(&s.outbox, token.mutation_id);
            let accepted = s.outbox.pause_unauthorized(token);
            if accepted && let Some((table, rid)) = target {
                s.cache.mark_record_status_dirty(&table, &rid);
            }
            (accepted, accepted)
        })
    }

    pub(crate) fn cancel_outbox_in_flight(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
    ) {
        self.settle_epoch(dispatch_clear_epoch, (), false, |s| {
            let target = mutation_target(&s.outbox, token.mutation_id);
            let ok = s.outbox.cancel_in_flight(token);
            if ok && let Some((table, rid)) = target {
                s.cache.mark_record_status_dirty(&table, &rid);
            }
            ((), ok)
        });
    }
}

fn mutation_target(outbox: &MutationQueue, id: MutationId) -> Option<(String, EntityId)> {
    outbox
        .mutations()
        .iter()
        .find(|m| m.id == id)
        .map(|m| (m.table.clone(), m.record_id.clone()))
}
