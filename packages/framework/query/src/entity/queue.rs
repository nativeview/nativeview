//! Outbox queue, undo/redo, persistence, and flusher-settlement methods on [`super::EntityStore`].

use crate::outbox::{
    CommitOutcome, ConflictPolicy, ConflictResolution, DispatchToken, MutationKind, MutationQueue,
    MutationStatus, OutboxError, OutboxFailureKind, OutboxLock, OutboxLockLease, OutboxSummary,
    QueuedMutation, TerminalFailurePolicy,
};
use crate::persist::{PersistError, QueryPersister};
use crate::types::MutationId;

use super::store::{dispatch_side_effects, EntityStore};
use super::types::{EntityRow, SnapshotStamp};
use super::value::{EntityId, EntityRecord};
use super::{EntityCache, PendingNotifications};

impl EntityStore {
    /// Enqueues a durable optimistic mutation into the integrated [`MutationQueue`], applying its
    /// overlay immediately and waking UI and outbox flushers outside the lock.
    pub fn enqueue_outbox(
        &self,
        table: impl Into<String>,
        record_id: impl Into<EntityId>,
        kind: MutationKind,
    ) -> Result<MutationId, OutboxError> {
        let now_ms = self.inner.clock.now_ms();
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let res = s
                .outbox
                .try_enqueue(&mut s.cache, table, record_id, kind, now_ms);
            let ok = res.is_ok();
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

    /// Toggles offline gating; transitioning `offline -> online` wakes the outbox flusher.
    pub fn set_offline(&self, offline: bool) {
        let outbox_wake = self.inner.state.with(|s| {
            let was_offline = s.outbox.is_offline();
            s.outbox.set_offline(offline);
            (was_offline && !offline)
                .then(|| s.outbox_wake_cb.clone())
                .flatten()
        });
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
            let retried = s.outbox.retry(id);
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
            let count = s.outbox.retry_all_failed();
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
        let (discarded, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let discarded = s.outbox.discard(&mut s.cache, id);
            let any = !discarded.is_empty();
            (
                discarded,
                s.cache.take_deferred_notifications(),
                any.then(|| s.wake_cb.clone()).flatten(),
                any.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        discarded
    }

    /// Discards every `TerminalFailed` outbox mutation and cascades to dependent `tmp:` mutations.
    pub fn discard_terminal_failed(&self) -> Vec<MutationId> {
        let (discarded, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let discarded = s.outbox.discard_terminal_failed(&mut s.cache);
            let any = !discarded.is_empty();
            (
                discarded,
                s.cache.take_deferred_notifications(),
                any.then(|| s.wake_cb.clone()).flatten(),
                any.then(|| s.outbox_wake_cb.clone()).flatten(),
            )
        });
        dispatch_side_effects(notifs, wake, outbox_wake);
        discarded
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
        let now_ms = self.inner.clock.now_ms();
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let res = s.outbox.try_undo(&mut s.cache, now_ms);
            let changed = matches!(res, Ok(Some(_)));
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

    /// Redoes the most recently undone mutation in the integrated outbox.
    pub fn redo(&self) -> Result<Option<MutationId>, OutboxError> {
        let now_ms = self.inner.clock.now_ms();
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let res = s.outbox.try_redo(&mut s.cache, now_ms);
            let changed = matches!(res, Ok(Some(_)));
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
        let now_ms = self.inner.clock.now_ms();
        let (res, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let res = s.outbox.clear_persisted(
                &mut s.cache,
                persister,
                storage_key,
                lock,
                lease,
                now_ms,
            );
            let ok = res.is_ok();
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

    /// Executes a scoped synchronous closure with direct access to both [`EntityCache`] and
    /// [`MutationQueue`], flushing deferred notifications and wakes strictly after the lock drops.
    pub fn with_cache_and_outbox<R>(
        &self,
        f: impl FnOnce(&mut EntityCache, &mut MutationQueue) -> R,
    ) -> R {
        let (out, notifs, wake, outbox_wake) = self.inner.state.with(|s| {
            let out = f(&mut s.cache, &mut s.outbox);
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
        self.inner.state.with(|s| {
            let id = s.outbox.next_dispatchable(now_ms).first()?.id;
            let token = s.outbox.begin_dispatch(id, now_ms)?;
            let mutation = s.outbox.mutations().iter().find(|m| m.id == id)?.clone();
            let epoch = self.clear_epoch();
            Some((mutation, token, epoch))
        })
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
            let (accepted, _) =
                s.outbox
                    .mark_failed_with_policy(&mut s.cache, token, failure, policy, now_ms);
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
            let accepted = s.outbox.pause_unauthorized(token);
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
        self.inner.state.with(|s| {
            if self.clear_epoch() == dispatch_clear_epoch {
                let _ = s.outbox.cancel_in_flight(token);
            }
        });
    }
}
