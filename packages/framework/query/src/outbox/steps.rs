//! Undo steps of [`super::MutationQueue`]: changes that get into the queue, are undone and are
//! redone together.

use std::collections::{BTreeMap, BTreeSet};
use std::slice;

use nativeview_codec::CodecError;

use crate::entity::{EntityCache, EntityId, EntityRow};
use crate::persist::PersistError;
use crate::types::MutationId;

use super::codec::{added_size, encode_outbox, OutboxImage, MAX_OUTBOX_BYTES};
use super::types::{
    compute_inverse, MutationKind, MutationStatus, OutboxError, QueuedMutation, RecordMutation,
    UndoEntry, UndoStep,
};
use super::{alloc_unique_mutation_id, derive_idempotency_key, MutationQueue};

/// Mutations that are ready for the queue but not in it yet.
struct Staged {
    mutations: Vec<QueuedMutation>,
    next_idempotency_seq: u64,
}

impl MutationQueue {
    /// A `tmp:` id for a new record, which no other record of this client has or had, also after a restart.
    #[must_use]
    pub fn new_temp_id(&mut self) -> EntityId {
        // The number is saved with the queue, and goes on from there.
        let number = self.next_idempotency_seq;
        self.next_idempotency_seq = number.wrapping_add(1).max(1);
        EntityId::temp(format!("{:x}-{number:x}", self.client_id))
    }

    /// Enqueues a change of one record, which is an undo step of its own.
    ///
    /// # Errors
    ///
    /// See [`Self::try_enqueue_step`].
    pub fn try_enqueue(
        &mut self,
        cache: &mut EntityCache,
        table: impl Into<String>,
        record_id: impl Into<EntityId>,
        kind: MutationKind,
        now_ms: u64,
    ) -> Result<MutationId, OutboxError> {
        let staged = self.stage(cache, [self.resolved(RecordMutation::new(table, record_id, kind))], now_ms)?;
        let id = staged.mutations[0].id;
        self.enqueue_step(cache, staged)?;
        Ok(id)
    }

    /// Enqueues changes of any number of records as one undo step, and applies their overlays.
    ///
    /// Either all of them get into the queue or none. Later changes of a record see the earlier ones. Returns the
    /// id of every change, in order.
    ///
    /// # Errors
    ///
    /// If the queue would be longer than its limit, or would no longer fit into its saved form. The queue, the
    /// history and `cache` are then as before.
    pub fn try_enqueue_step(
        &mut self,
        cache: &mut EntityCache,
        changes: impl IntoIterator<Item = RecordMutation>,
        now_ms: u64,
    ) -> Result<Vec<MutationId>, OutboxError> {
        let changes: Vec<RecordMutation> = changes.into_iter().map(|change| self.resolved(change)).collect();
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        let staged = self.stage(cache, changes, now_ms)?;
        self.enqueue_step(cache, staged)
    }

    /// Undoes the last step: the newest change first. Returns the ids of the changes that do so, none if there is
    /// no step.
    ///
    /// # Errors
    ///
    /// See [`Self::try_enqueue_step`].
    pub fn try_undo(&mut self, cache: &mut EntityCache, now_ms: u64) -> Result<Vec<MutationId>, OutboxError> {
        let Some((step, older)) = self.undo_stack.split_last() else {
            return Ok(Vec::new());
        };
        let staged = self.stage(cache, step.iter().rev().map(UndoEntry::to_undo), now_ms)?;
        let size = self.size_with(&staged, &UndoStep::new(), [older, &[]], [&self.redo_stack, slice::from_ref(step)])?;
        let mut step = self.undo_stack.pop().unwrap_or_default();
        for (entry, mutation) in step.iter_mut().rev().zip(&staged.mutations) {
            entry.last_mutation_id = mutation.id;
        }
        self.redo_stack.push(step);
        Ok(self.publish(cache, staged, size))
    }

    /// Redoes the step that was undone last. Returns the ids of the changes that do so, none if there is no step.
    ///
    /// # Errors
    ///
    /// See [`Self::try_enqueue_step`].
    pub fn try_redo(&mut self, cache: &mut EntityCache, now_ms: u64) -> Result<Vec<MutationId>, OutboxError> {
        let Some((step, earlier)) = self.redo_stack.split_last() else {
            return Ok(Vec::new());
        };
        let staged = self.stage(cache, step.iter().map(UndoEntry::to_redo), now_ms)?;
        let size = self.size_with(&staged, &UndoStep::new(), [&self.undo_stack, slice::from_ref(step)], [earlier, &[]])?;
        let mut step = self.redo_stack.pop().unwrap_or_default();
        for (entry, mutation) in step.iter_mut().zip(&staged.mutations) {
            entry.last_mutation_id = mutation.id;
        }
        self.undo_stack.push(step);
        Ok(self.publish(cache, staged, size))
    }

    /// The change with `tmp:` ids replaced by those the server has given.
    fn resolved(&self, mut change: RecordMutation) -> RecordMutation {
        if change.record_id.is_temp() {
            change.record_id = self.resolve_id(&change.record_id).clone();
        }
        let mut refs = BTreeSet::new();
        change.kind.collect_temp_refs(&mut refs);
        for tmp_id in &refs {
            change.kind.rewrite_temp_id(tmp_id, self.resolve_id(tmp_id));
        }
        change
    }

    /// Gives every change its ids and its server baseline, if there is room for all of them.
    fn stage<I>(&self, cache: &EntityCache, changes: I, now_ms: u64) -> Result<Staged, OutboxError>
    where
        I: IntoIterator<Item = RecordMutation, IntoIter: ExactSizeIterator>,
    {
        let changes = changes.into_iter();
        if self.queue.len() + changes.len() > self.max_queue_len {
            return Err(OutboxError::QueueFull {
                max_len: self.max_queue_len,
            });
        }
        // Ids go up, so that nearly always the next one is above all others and none of them has to be remembered.
        let highest = self.used_mutation_ids().max();
        let mut used_ids = BTreeSet::new();
        let mut next_idempotency_seq = self.next_idempotency_seq;
        let mut mutations = Vec::with_capacity(changes.len());
        for RecordMutation { table, record_id, kind } in changes {
            let mut id = alloc_unique_mutation_id(self.client_id, cache, &used_ids)?;
            if highest.is_some_and(|highest| id <= highest) {
                used_ids.extend(self.used_mutation_ids());
                id = alloc_unique_mutation_id(self.client_id, cache, &used_ids)?;
            }
            used_ids.insert(id);
            let server_row = cache.server_row(&table, &record_id);
            mutations.push(QueuedMutation {
                id,
                idempotency_key: derive_idempotency_key(self.client_id, next_idempotency_seq),
                attempt_token: 0,
                base_version: server_row.map_or(0, |row| row.version),
                base_fields: server_row.map(|row| row.fields.clone()),
                table,
                record_id,
                kind,
                status: MutationStatus::Pending,
                attempts: 0,
                enqueued_at_ms: now_ms,
                retry_after_ms: 0,
                last_error: None,
            });
            next_idempotency_seq = next_idempotency_seq.wrapping_add(1).max(1);
        }
        Ok(Staged {
            mutations,
            next_idempotency_seq,
        })
    }

    fn enqueue_step(&mut self, cache: &mut EntityCache, staged: Staged) -> Result<Vec<MutationId>, OutboxError> {
        let step = undo_step(cache, &staged.mutations);
        let size = if step.is_empty() {
            self.size_with(&staged, &step, [&self.undo_stack, &[]], [&self.redo_stack, &[]])?
        } else {
            let too_old = (self.undo_stack.len() + 1).saturating_sub(self.max_undo_depth);
            let kept = &self.undo_stack[too_old..];
            let size = self.size_with(&staged, &step, [kept, slice::from_ref(&step)], [&[], &[]])?;
            self.undo_stack.drain(..too_old);
            self.undo_stack.push(step);
            self.redo_stack.clear();
            size
        };
        Ok(self.publish(cache, staged, size))
    }

    /// How many bytes the saved outbox has at most with `staged` in the queue and these steps in the history, if it can
    /// still be saved. `new` is the step among them that was not there before.
    fn size_with(
        &self,
        staged: &Staged,
        new: &UndoStep,
        undo: [&[UndoStep]; 2],
        redo: [&[UndoStep]; 2],
    ) -> Result<usize, OutboxError> {
        let error = |error: CodecError| OutboxError::Persist(PersistError::Storage(error.to_string()));
        // Encoding everything takes longer the more there is, and usually there is a lot of room.
        if let Some(size) = self.saved_size {
            let size = size + added_size(&staged.mutations, new).map_err(error)?;
            if size <= MAX_OUTBOX_BYTES {
                return Ok(size);
            }
        }
        encode_outbox(&OutboxImage {
            client_id: self.client_id,
            next_idempotency_seq: staged.next_idempotency_seq,
            queue: [&self.queue, &staged.mutations],
            id_rewrites: &self.id_rewrites,
            undo,
            redo,
        })
        .map(|bytes| bytes.len())
        .map_err(error)
    }

    fn publish(&mut self, cache: &mut EntityCache, staged: Staged, size: usize) -> Vec<MutationId> {
        let ids = staged.mutations.iter().map(|mutation| mutation.id).collect();
        cache.push_overlays(staged.mutations.iter().map(QueuedMutation::overlay));
        self.next_idempotency_seq = staged.next_idempotency_seq;
        self.queue.extend(staged.mutations);
        self.saved_size = Some(size);
        ids
    }
}

/// What takes `mutations` back, given that the overlays in `cache` are those before them.
fn undo_step(cache: &EntityCache, mutations: &[QueuedMutation]) -> UndoStep {
    let mut rows: BTreeMap<(&str, &EntityId), Option<EntityRow>> = BTreeMap::new();
    let mut step = UndoStep::with_capacity(mutations.len());
    for mutation in mutations {
        let QueuedMutation { table, record_id, kind, .. } = mutation;
        let row = rows
            .entry((table, record_id))
            .or_insert_with(|| cache.effective_row(table, record_id));
        if let Some(inverse) = compute_inverse(kind, row.as_ref().filter(|row| !row.deleted)) {
            step.push(UndoEntry {
                source_mutation_id: mutation.id,
                last_mutation_id: mutation.id,
                table: table.clone(),
                record_id: record_id.clone(),
                forward: kind.clone(),
                inverse,
            });
        }
        kind.apply_to(record_id, row);
    }
    step
}
