//! Reactive durable-outbox status and control hook ([`use_outbox`] / [`UseOutbox`]).

use nativeview_query::{
    EntityId, EntityRecord, MutationId, MutationKind, OutboxError, OutboxSummary, QueuedMutation,
    RecordMutation,
};
use nativeview_reactive::StoredValue;

use crate::bridge::{consume_bridge, QueryBridge};

/// `Copy` reactive handle for inspecting and controlling the provider-scoped [`EntityStore`](nativeview_query::EntityStore)
/// outbox (sync status badges, offline toggle, retry/discard actions, undo/redo, and queueing).
#[derive(Clone, Copy)]
pub struct UseOutbox {
    bridge: StoredValue<QueryBridge>,
}

impl UseOutbox {
    #[inline]
    fn track(&self) {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.outbox_trigger().track();
        });
    }

    /// Returns a zero-allocation aggregate [`OutboxSummary`] snapshot.
    #[inline]
    pub fn summary(&self) -> OutboxSummary {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.outbox_trigger().track();
            b.entity_store().outbox_summary()
        })
    }

    /// Returns `true` while one or more outbox mutations are actively `InFlight` (0 allocs).
    #[inline]
    pub fn is_syncing(&self) -> bool {
        self.summary().in_flight > 0
    }

    /// Returns `true` when one or more outbox mutations are `Pending` or `InFlight` (0 allocs).
    #[inline]
    pub fn has_pending(&self) -> bool {
        let s = self.summary();
        s.pending > 0 || s.in_flight > 0
    }

    /// Returns `true` when one or more outbox mutations are failed or conflicted (0 allocs).
    #[inline]
    pub fn has_errors(&self) -> bool {
        self.summary().has_errors()
    }

    /// Returns `true` when offline dispatch gating is currently enabled (0 allocs).
    #[inline]
    pub fn is_offline(&self) -> bool {
        self.summary().offline
    }

    /// Toggles offline dispatch gating; transitioning `offline -> online` wakes any attached
    /// provider outbox flusher immediately.
    #[inline]
    pub fn set_offline(&self, offline: bool) {
        self.bridge
            .with(|b| b.entity_store().set_offline(offline));
    }

    /// Returns a snapshot of all `Failed` and `TerminalFailed` queued mutations.
    pub fn failed_mutations(&self) -> Vec<QueuedMutation> {
        self.track();
        self.bridge
            .with(|b| b.entity_store().failed_mutations())
    }

    /// Returns a snapshot of all `Conflicted` queued mutations.
    pub fn conflicted_mutations(&self) -> Vec<QueuedMutation> {
        self.track();
        self.bridge
            .with(|b| b.entity_store().conflicted_mutations())
    }

    /// Manually transitions a `Failed` or `Conflicted` mutation back to immediate `Pending`.
    #[inline]
    pub fn retry(&self, id: MutationId) -> bool {
        self.bridge
            .with(|b| b.entity_store().retry_mutation(id))
    }

    /// Re-arms every retryable `Failed` mutation back to immediate `Pending`.
    #[inline]
    pub fn retry_all_failed(&self) -> usize {
        self.bridge
            .with(|b| b.entity_store().retry_all_failed())
    }

    /// Discards `id`, rolls back its overlay, and cascades to any dependent `tmp:` mutations.
    #[inline]
    pub fn discard(&self, id: MutationId) -> Vec<MutationId> {
        self.bridge
            .with(|b| b.entity_store().discard_mutation(id))
    }

    /// Discards every `TerminalFailed` mutation and cascades to any dependent `tmp:` mutations.
    #[inline]
    pub fn discard_all_terminal_failed(&self) -> Vec<MutationId> {
        self.bridge
            .with(|b| b.entity_store().discard_terminal_failed())
    }

    /// Returns `true` when there is a step to undo (0 allocs).
    #[inline]
    pub fn can_undo(&self) -> bool {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.outbox_trigger().track();
            b.entity_store().can_undo()
        })
    }

    /// Returns `true` when there is an undone step to redo (0 allocs).
    #[inline]
    pub fn can_redo(&self) -> bool {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.outbox_trigger().track();
            b.entity_store().can_redo()
        })
    }

    /// Undoes the last step. Returns the changes that do so, none if there is no step.
    #[inline]
    pub fn undo(&self) -> Result<Vec<MutationId>, OutboxError> {
        self.bridge.with(|b| b.entity_store().undo())
    }

    /// Redoes the step that was undone last. Returns the changes that do so, none if there is no step.
    #[inline]
    pub fn redo(&self) -> Result<Vec<MutationId>, OutboxError> {
        self.bridge.with(|b| b.entity_store().redo())
    }

    /// Enqueues an `Insert` outbox mutation for a typed [`EntityRecord`].
    #[inline]
    pub fn enqueue_record_insert<R: EntityRecord>(
        &self,
        record: &R,
    ) -> Result<MutationId, OutboxError> {
        self.bridge
            .with(|b| b.entity_store().enqueue_record_insert(record))
    }

    /// Enqueues a durable optimistic mutation into the provider-scoped outbox.
    #[inline]
    pub fn enqueue_outbox(
        &self,
        table: impl Into<String>,
        id: impl Into<EntityId>,
        kind: MutationKind,
    ) -> Result<MutationId, OutboxError> {
        self.bridge
            .with(|b| b.entity_store().enqueue_outbox(table, id, kind))
    }

    /// Enqueues changes of any number of records as one undo step: all of them, or none if they do not fit.
    #[inline]
    pub fn enqueue_outbox_step(
        &self,
        changes: impl IntoIterator<Item = RecordMutation>,
    ) -> Result<Vec<MutationId>, OutboxError> {
        self.bridge
            .with(|b| b.entity_store().enqueue_outbox_step(changes))
    }
}

/// Returns a `Copy` reactive handle bound to the nearest [`crate::QueryClientProvider`]'s outbox.
#[inline]
pub fn use_outbox() -> UseOutbox {
    UseOutbox {
        bridge: StoredValue::new(consume_bridge()),
    }
}
