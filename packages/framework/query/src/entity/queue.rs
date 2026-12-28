//! Outbox queue, undo/redo, persistence, and flusher-settlement methods on [`super::EntityStore`].

use crate::outbox::{
    CommitOutcome, ConflictPolicy, ConflictResolution, DispatchToken, MutationKind, MutationQueue,
    MutationStatus, OutboxError, OutboxFailureKind, OutboxLock, OutboxLockLease, OutboxSummary,
    QueuedMutation, TerminalFailurePolicy,
};
use crate::persist::{PersistError, QueryPersister};
use crate::types::MutationId;

use super::store::{dispatch_side_effects, EntityStore, EntityStoreState};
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
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let (res, changed) = f(s, now_ms);
            if changed {
                s.cache.mark_outbox_dirty();
            }
            (
                res,
                s.cache.take_deferred_notifications(),
                changed.then(|| s.wake_cb.clone()).flatten(),
                changed.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        res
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

    /// Undoes the most recent user mutation in the integrated outbox.
    pub fn undo(&self) -> Result<Option<MutationId>, OutboxError> {
        self.mutate_outbox(|s, now_ms| {
            let res = s.outbox.try_undo(&mut s.cache, now_ms);
            let changed = matches!(res, Ok(Some(_)));
            (res, changed)
        })
    }

    /// Redoes the most recently undone mutation in the integrated outbox.
    pub fn redo(&self) -> Result<Option<MutationId>, OutboxError> {
        self.mutate_outbox(|s, now_ms| {
            let res = s.outbox.try_redo(&mut s.cache, now_ms);
            let changed = matches!(res, Ok(Some(_)));
            (res, changed)
        })
    }

    /// Returns `true` when at least one mutation can be undone.
    #[inline]
    pub fn can_undo(&self) -> bool {
        self.inner.state.with(|s| s.outbox.can_undo())
    }

    /// Returns `true` when at least one undone mutation can be redone.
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
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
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
                        s.cache.take_deferred_notifications(),
                        s.wake_cb.clone(),
                        s.outbox_wake_cb.clone(),
                    )
                }
                Ok(None) => (Ok(None), PendingNotifications::default(), None, None),
                Err(err) => (Err(err), PendingNotifications::default(), None, None),
            }
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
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
        let (out, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let before = (s.outbox.summary(), s.outbox.can_undo(), s.outbox.can_redo());
            let out = f(&mut s.cache, &mut s.outbox);
            let after = (s.outbox.summary(), s.outbox.can_undo(), s.outbox.can_redo());
            if before != after {
                s.cache.mark_outbox_dirty();
            }
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            (
                out,
                s.cache.take_deferred_notifications(),
                wake,
                s.outbox_wake_cb.clone(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        out
    }

    // -------------------------------------------------------------------------
    // Internal helpers for `crate::outbox::driver`
    // -------------------------------------------------------------------------

    pub(crate) fn begin_next_outbox_dispatch(
        &self,
        now_ms: u64,
    ) -> Option<(QueuedMutation, DispatchToken, u64)> {
        let (res, wake) = self.inner.state.with(|s| {
            let Some(id) = s.outbox.next_dispatchable(now_ms).first().map(|m| m.id) else {
                return (None, None);
            };
            let Some(token) = s.outbox.begin_dispatch(id, now_ms) else {
                return (None, None);
            };
            let Some(mutation) = s.outbox.mutations().iter().find(|m| m.id == id).cloned() else {
                return (None, None);
            };
            s.cache.mark_outbox_dirty();
            s.cache
                .mark_record_status_dirty(&mutation.table, &mutation.record_id);
            let epoch = self.clear_epoch();
            (Some((mutation, token, epoch)), s.wake_cb.clone())
        });
        if let Some(cb) = wake {
            cb();
        }
        res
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
        let (committed, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            if self.clear_epoch() != dispatch_clear_epoch {
                return (false, PendingNotifications::default(), None, None);
            }
            let committed = s.outbox.commit_mutation(&mut s.cache, token, outcome);
            if committed {
                s.cache.mark_outbox_dirty();
            }
            (
                committed,
                s.cache.take_deferred_notifications(),
                committed.then(|| s.wake_cb.clone()).flatten(),
                committed.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        committed
    }

    pub(crate) fn settle_outbox_failure(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
        failure: OutboxFailureKind,
        policy: TerminalFailurePolicy,
        now_ms: u64,
    ) -> bool {
        let (accepted, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            if self.clear_epoch() != dispatch_clear_epoch {
                return (false, PendingNotifications::default(), None, None);
            }
            let target = s
                .outbox
                .mutations()
                .iter()
                .find(|m| m.id == token.mutation_id)
                .map(|m| (m.table.clone(), m.record_id.clone()));
            let (accepted, _) =
                s.outbox
                    .mark_failed_with_policy(&mut s.cache, token, failure, policy, now_ms);
            if accepted {
                s.cache.mark_outbox_dirty();
                if let Some((table, rid)) = target {
                    s.cache.mark_record_status_dirty(&table, &rid);
                }
            }
            (
                accepted,
                s.cache.take_deferred_notifications(),
                accepted.then(|| s.wake_cb.clone()).flatten(),
                accepted.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        accepted
    }

    pub(crate) fn settle_outbox_conflict(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
        server_row: EntityRow,
        stamp: SnapshotStamp,
        policy: ConflictPolicy,
    ) -> Option<ConflictResolution> {
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            if self.clear_epoch() != dispatch_clear_epoch {
                return (None, PendingNotifications::default(), None, None);
            }
            let res = s
                .outbox
                .resolve_conflict(&mut s.cache, token, server_row, stamp, policy);
            let ok = res.is_some();
            if ok {
                s.cache.mark_outbox_dirty();
            }
            (
                res,
                s.cache.take_deferred_notifications(),
                ok.then(|| s.wake_cb.clone()).flatten(),
                ok.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        res
    }

    pub(crate) fn settle_outbox_unauthorized(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
    ) -> bool {
        let (accepted, wake) = self.inner.state.with(|s| {
            if self.clear_epoch() != dispatch_clear_epoch {
                return (false, None);
            }
            let target = s
                .outbox
                .mutations()
                .iter()
                .find(|m| m.id == token.mutation_id)
                .map(|m| (m.table.clone(), m.record_id.clone()));
            let accepted = s.outbox.pause_unauthorized(token);
            if accepted {
                s.cache.mark_outbox_dirty();
                if let Some((table, rid)) = target {
                    s.cache.mark_record_status_dirty(&table, &rid);
                }
            }
            (accepted, accepted.then(|| s.wake_cb.clone()).flatten())
        });
        if let Some(cb) = wake {
            cb();
        }
        accepted
    }

    pub(crate) fn cancel_outbox_in_flight(
        &self,
        token: DispatchToken,
        dispatch_clear_epoch: u64,
    ) {
        let wake = self.inner.state.with(|s| {
            if self.clear_epoch() != dispatch_clear_epoch {
                return None;
            }
            let target = s
                .outbox
                .mutations()
                .iter()
                .find(|m| m.id == token.mutation_id)
                .map(|m| (m.table.clone(), m.record_id.clone()));
            if s.outbox.cancel_in_flight(token) {
                s.cache.mark_outbox_dirty();
                if let Some((table, rid)) = target {
                    s.cache.mark_record_status_dirty(&table, &rid);
                }
                s.wake_cb.clone()
            } else {
                None
            }
        });
        if let Some(cb) = wake {
            cb();
        }
    }
}
